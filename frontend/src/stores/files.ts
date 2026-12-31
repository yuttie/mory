import { computed, shallowRef } from 'vue';
import type { ShallowRef } from 'vue';
import { defineStore } from 'pinia';

import * as api from '@/api';
import type { PlanChange, PlansChanged } from '@/plans';
import type { TableChange, TableChanged } from '@/tables';
import type { TaskChange } from '@/task';
import type {
    ImageSearchReport,
    IndexingResponse,
    ListEntry2,
    SearchRequest,
    SearchResponse,
    SearchStatusResponse,
} from '@/api';
import {
    applyEntryDelta,
    clearEntries,
    readCacheBase,
    readEntriesAt,
    readEntryAt,
    replaceEntries,
} from '@/idb';
import { whileSignedIn } from '@/signed-in';

// The single frontend entry point for file-related operations.
//
// Notes are files in a Git repository, so the repository's HEAD commit ID identifies the
// exact state a listing was taken at. That gives the cache a cheap, exact validity test:
// a listing persisted in IndexedDB may be served verbatim as long as its commit ID still
// matches HEAD, and must be refetched otherwise.
//
// The listing lives here once and every consumer reads the same array, which is what
// keeps the app affordable on mobile.
//
// Persisted rows are the source of truth for syncing, and always describe exactly one commit.
// A sync sends that commit as `since`, so the backend can reply with just what changed instead
// of the whole listing. In-memory optimistic patches never reach IndexedDB: they would corrupt
// that base.
//
// Whatever here reads or changes a file is asked for again after a login, where the session had
// expired, so nobody has a refusal of that kind to answer for. What lists or searches them is refused
// as it comes, for the view to say what to list by then.

// How long to wait before asking again after the backend served a listing older than HEAD,
// which it does while a cold rebuild is still running. Without this, a component calling
// `list()` in a loop would spin against a warming cache.
export const LAGGING_RETRY_MS = 1000;

export const useFilesStore = defineStore('files', () => {
    // A `shallowRef` rather than a `ref`: the list can hold thousands of entries, and deep
    // reactivity would wrap every one of them in a proxy. Consumers only read entries and
    // derive from them, so replacing the array wholesale is enough to drive updates — and it
    // keeps the array structured-cloneable for IndexedDB.
    const entriesRef: ShallowRef<ListEntry2[]> = shallowRef([]);

    // By path, worked out once a listing for all that ask, as a table draws many images at a time.
    const versions = computed(() => new Map(entriesRef.value.map((entry) => [entry.path, entry.version])));

    // The primary structure. A delta names paths, so applying one has to be a keyed update;
    // rebuilding `entriesRef` from this once per sync keeps the shared-array contract every
    // consumer already reads through.
    let entryMap: Map<string, ListEntry2> = new Map();

    // The commit `entryMap` describes exactly, or `null` once an optimistic patch has touched it:
    // a delta is computed by the backend against the persisted commit, so applying one to a
    // locally-patched map would compound the patch instead of replacing it. A commit rather than a
    // flag because the persisted rows are shared by every tab: another tab's sync moves them on
    // while this map stays where it was, and a delta from their commit would then skip whatever
    // happened in between.
    let mapCommit: string | null = null;
    // The schema `entryMap` was listed under, which a delta's base must match as its commit must:
    // another tab may have listed the same commit again under a newer schema, which says something
    // new of files a delta never names.
    let mapSchema: number | undefined;

    // When the last sync returned a commit older than HEAD, so `list()` does not spin while the
    // backend finishes a rebuild.
    let laggingUntil = 0;

    // The map `entriesRef` was last built from. A sync that brought no change keeps `entryMap`, and
    // so the published array: a new array of the same entries would make every consumer work out
    // all it derives again, and over Home's task lists that held the page for most of a second.
    let publishedMap = entryMap;

    function publish(): ListEntry2[] {
        if (publishedMap !== entryMap) {
            entriesRef.value = Array.from(entryMap.values());
            publishedMap = entryMap;
        }
        return entriesRef.value;
    }

    // The commit ID the in-memory list is known to be correct for, or `null` when the list is
    // absent, unvalidated, or invalidated by a mutation. Nothing is ever persisted or served
    // as current while this is `null`.
    const validatedCommitIdRef: ShallowRef<string | null> = shallowRef(null);
    // `mapSchema`, published with the listing, for what records something worked out from it: the
    // same commit listed under another schema may say something new of its files, which is what
    // a schema is bumped for.
    const listedSchemaRef: ShallowRef<number | undefined> = shallowRef(undefined);

    const isLoadingRef = shallowRef(false);
    const errorRef: ShallowRef<unknown> = shallowRef(null);

    // Collapses concurrent requests for the same stale data into one refresh.
    let inflight: Promise<ListEntry2[]> | null = null;

    // The save under way of each note, for a read of the note to wait for: a save can wait as long as
    // a login does, and its reader leave the note and come back to it meanwhile. Read before the save
    // is made, the note would be shown without what they typed, and as saved.
    const noteWrites = new Map<string, Promise<unknown>>();

    // Bumped by every invalidation. A sync that started before the bump must not adopt its result:
    // a mutation has landed since it read HEAD, so what it fetched no longer describes the
    // repository. What it persists is checked against the rows it was computed from instead.
    let epoch = 0;

    // Bring the store up to date in a single request.
    //
    // The persisted rows and their commit ID are the delta base: sending that commit as `since`
    // lets the backend reply with only what changed. The response's `commit` is authoritative --
    // the client can no longer label a listing with a commit it did not come from, which is what
    // let a pre-save listing be cached as valid for a post-save commit.
    //
    // Only ever called through `sync()`, which serializes concurrent callers onto one run.
    async function syncOnce(): Promise<ListEntry2[]> {
        const startEpoch = epoch;

        // Only the commit ID and its schema are needed to ask; the rows themselves are read only
        // if a delta actually comes back. A cache that fails to open yields no base, and the
        // backend then answers with a full listing.
        const { commit: base, schema } = await readCacheBase();
        const response = await api.getEntries(base ?? undefined, schema);

        if (epoch !== startEpoch) {
            // A mutation invalidated the cache while this ran. Its optimistic patch to the
            // in-memory list is newer than what we fetched, so leave both alone and let the next
            // sync fetch a listing that accounts for the mutation.
            return entriesRef.value;
        }

        let next: Map<string, ListEntry2>;
        if (response.kind === 'full') {
            next = new Map(response.entries.map((entry) => [entry.path, entry]));
            await replaceEntries(base, response.commit, response.entries, response.schema);
        }
        else {
            // A delta is computed against the persisted rows, so it has to be applied to them --
            // never to a map an optimistic patch has already touched, which would compound the
            // patch rather than replace it, nor to one another tab's sync has left behind.
            if (mapCommit === base && mapSchema === schema) {
                // Nothing changed is the usual answer, and keeping the map then keeps the listing
                // every consumer derives from.
                const unchanged = response.changed.length === 0 && response.deleted.length === 0;
                next = unchanged ? entryMap : new Map(entryMap);
            }
            else {
                const rows = typeof base === 'string' ? await readEntriesAt<ListEntry2>(base) : null;
                if (rows === null) {
                    // No readable base to apply to, or rows another tab has moved on from it since
                    // it was read. Ask again from what they describe now.
                    validatedCommitIdRef.value = null;
                    return publish();
                }
                next = new Map(rows.map((entry) => [entry.path, entry]));
            }

            // The delta applies to the base we sent. If the backend answered against a different
            // one -- another tab synced in between -- the rows we hold are not that base, so drop
            // them and take a full listing next time.
            if (response.base !== base) {
                validatedCommitIdRef.value = null;
                return publish();
            }
            for (const path of response.deleted) {
                next.delete(path);
            }
            for (const entry of response.changed) {
                next.set(entry.path, entry);
            }
            await applyEntryDelta(
                response.base,
                response.commit,
                response.changed,
                response.deleted,
                response.schema,
            );
        }

        if (epoch !== startEpoch) {
            // A mutation landed while the rows were being written. They describe their commit all
            // the same, and serve as the next sync's base; but the listing in memory, patched or
            // not, is not to be replaced by one older than that mutation and called current.
            return entriesRef.value;
        }
        entryMap = next;
        mapCommit = response.commit;
        // As `applyEntryDelta` records it: a delta listed under another schema than its base's
        // leaves rows of neither.
        mapSchema = response.kind === 'full' || response.schema === schema ? response.schema : undefined;
        listedSchemaRef.value = mapSchema;

        if (response.commit === response.head) {
            validatedCommitIdRef.value = response.commit;
        }
        else {
            // The backend served the commit its cache actually describes, which lags HEAD while
            // it is still syncing. Honest rather than wrong, but not current: hold the rows
            // without claiming they are, and back off before asking again.
            validatedCommitIdRef.value = null;
            laggingUntil = Date.now() + LAGGING_RETRY_MS;
        }
        return publish();
    }

    function sync(): Promise<ListEntry2[]> {
        if (inflight !== null) {
            // A refresh is already running against the same HEAD; join it instead of
            // duplicating the work.
            return inflight;
        }

        isLoadingRef.value = true;
        errorRef.value = null;

        inflight = syncOnce()
            .catch((error) => {
                errorRef.value = error;
                throw error;
            })
            .finally(() => {
                inflight = null;
                isLoadingRef.value = false;
            });

        return inflight;
    }

    // One retry covers the case where we joined a sync that a mutation invalidated underneath
    // us: that run deliberately discards its result, so a second, fresh run is what produces
    // the post-mutation listing. Bounded, so a repository being written to continuously cannot
    // spin here.
    async function syncValidated(): Promise<ListEntry2[]> {
        const first = await sync();
        if (validatedCommitIdRef.value !== null) {
            return first;
        }
        return await sync();
    }

    // The listing, from memory when it is known current and from the cache or the API
    // otherwise. Cheap enough to call from every consumer's `onMounted`.
    function list(): Promise<ListEntry2[]> {
        if (validatedCommitIdRef.value !== null) {
            return Promise.resolve(entriesRef.value);
        }
        if (Date.now() < laggingUntil && entryMap.size > 0) {
            // The backend last answered with a commit older than HEAD, so it is still syncing.
            // Serve what we have rather than hammering it; the next call past the backoff picks
            // up the rest.
            return Promise.resolve(entriesRef.value);
        }
        return syncValidated();
    }

    // Re-validate against HEAD. With a delta base in hand this costs one small request when
    // nothing has changed, and sends only what moved when something has.
    function refresh(): Promise<ListEntry2[]> {
        return syncValidated();
    }

    // Mark the store stale after a mutation. HEAD has moved, so the in-memory list may no longer
    // be served as current.
    //
    // The persisted rows and their commit ID deliberately stay: they are the delta base for the
    // next sync. Deleting them is exactly what forced the full refetch this change exists to
    // avoid -- every save cost the whole listing again.
    function invalidate(): void {
        epoch += 1;
        validatedCommitIdRef.value = null;
        laggingUntil = 0;
    }

    // Apply a mutation's known effect to the in-memory list so the UI updates immediately, while
    // marking the store stale: the authoritative listing arrives on the next sync.
    //
    // In memory only. The persisted rows must keep describing exactly the commit recorded beside
    // them, or the next delta would be applied to a base the backend never saw.
    async function patchEntries(patch: (entries: ListEntry2[]) => ListEntry2[]): Promise<void> {
        const patched = patch(Array.from(entryMap.values()));
        entryMap = new Map(patched.map((entry) => [entry.path, entry]));
        mapCommit = null;
        publish();
        invalidate();
    }

    // Forget everything, in memory and on disk. Used on logout: the listing describes a
    // private repository and must not outlive the session that fetched it.
    async function clear(): Promise<void> {
        entryMap = new Map();
        mapCommit = null;
        listedSchemaRef.value = undefined;
        publish();
        errorRef.value = null;
        await clearPersisted();
    }

    // Forget what is on disk, which would outlive the session too, but keep the listing in memory,
    // until the page is closed or its reader logs in again. Used as a session expires: the views
    // are left as they were under the login, and one whose task or note went from the listing
    // would close it, with what was typed in it.
    async function clearPersisted(): Promise<void> {
        invalidate();
        // Rows and commit ID together, or the commit would label rows that are not there.
        await clearEntries();
    }

    // The file and the version it is at, which a write of it names; `undefined` where the answer
    // named none, which a write must not be sent over (`ReadWithoutVersion`). Read `quietly`, for what
    // nobody asked for, it asks for no login where the session has expired, and is refused.
    async function readVersion(path: string, etag?: string, quietly = false): Promise<{ content: string | null; etag: string | undefined }> {
        await noteWrites.get(path);
        const read = () => api.getFile(path, etag);
        return quietly ? read() : whileSignedIn(read);
    }

    // Resolves to the ETag of what it wrote, for a write after it to be checked against.
    async function writeChecked(path: string, content: string, expectedETag: string): Promise<string | undefined> {
        const written = await whileSignedIn(() => api.saveFileChecked(path, content, expectedETag));
        invalidate();
        return written;
    }

    // A note saved over the version named, or made for `absent`: what moried wrote, which holds
    // the `created_at` it gives a new note, and the version that is.
    async function writeNote(path: string, content: string, expectedETag: string): Promise<{ version: string | undefined; content: string }> {
        const writing = whileSignedIn(() => api.saveNoteChecked(path, content, expectedETag));
        const settled = Promise.allSettled([noteWrites.get(path), writing]);
        noteWrites.set(path, settled);
        void settled.then(() => {
            if (noteWrites.get(path) === settled) {
                noteWrites.delete(path);
            }
        });
        const written = await writing;
        invalidate();
        return written;
    }

    async function read(path: string): Promise<string> {
        const res = await whileSignedIn(() => api.getNote(path));
        return res.data;
    }

    // Creates the file or replaces its content; the repository does not distinguish.
    async function write(path: string, content: string): Promise<void> {
        await whileSignedIn(() => api.addNote(path, content));
        // The new entry's size, MIME type and metadata are decided by the backend, so the
        // listing cannot be patched locally: invalidate and let the next sync fetch it.
        invalidate();
    }

    // Gives a file another name where it stands, with the files under it, and gives what moried
    // renamed for it, the file first. They are in the listing at once, as a move's are.
    function rename(path: string, name: string): Promise<[string, string][]> {
        return moved(() => api.renameNote(path, name));
    }

    // Moves a note in the note tree into `folder`, `''` for the top level, with the files under it,
    // and gives what moried renamed for it, the note first. They are in the listing at once, as one
    // rename is.
    function moveNote(path: string, folder: string): Promise<[string, string][]> {
        return moved(() => api.moveNote(path, folder));
    }

    // Moves a task in the task tree, with its subtasks, as `moveNote` moves a note.
    function moveTask(path: string, parent: string | null): Promise<[string, string][]> {
        return moved(() => api.moveTask(path, parent));
    }

    // Changes the day plans as moried makes the changes, in one commit. The months it wrote are
    // not in the listing until the next sync, as after any write.
    async function changePlans(changes: readonly PlanChange[]): Promise<PlansChanged> {
        const changed = await whileSignedIn(() => api.changePlans(changes));
        if (changed.commit !== null) {
            invalidate();
        }
        return changed;
    }

    // What is wrong in the tables the notes declare, as the health check asks.
    function tableProblems() {
        return api.getTableProblems();
    }

    // Changes the rows of a table, as moried makes the changes, in one commit.
    async function changeTable(path: string, version: string, changes: readonly TableChange[]): Promise<TableChanged> {
        const changed = await whileSignedIn(() => api.changeTable(path, version, changes));
        if (changed.commit !== null) {
            invalidate();
        }
        return changed;
    }

    async function moved(move: () => Promise<[string, string][]>): Promise<[string, string][]> {
        const renames = await whileSignedIn(move);
        const renamed = new Map(renames);
        await patchEntries((entries) => entries.map((entry) => {
            const to = renamed.get(entry.path);
            return to === undefined ? entry : { ...entry, path: to };
        }));
        return renames;
    }

    // Deletes a file: whatever is there, or only the version named, where moried refuses with 412
    // one changed since.
    async function remove(path: string, version?: string): Promise<boolean> {
        const res = await whileSignedIn(() => api.deleteNote(path, version));
        const deleted = res.data === true;
        if (deleted) {
            await patchEntries((entries) => entries.filter((entry) => entry.path !== path));
        }
        return deleted;
    }

    // Changes a task as moried changes one. What the listing holds of it is decided by the
    // backend, so the listing is invalidated rather than patched.
    async function changeTask(path: string, version: string, change: TaskChange) {
        const changed = await whileSignedIn(() => api.changeTask(path, version, change));
        if (changed.commit !== null) {
            invalidate();
        }
        return changed;
    }

    // Makes tasks, all in one commit or none.
    async function createTasks(tasks: readonly { path: string; task: TaskChange }[]) {
        const created = await whileSignedIn(() => api.createTasks(tasks));
        invalidate();
        return created;
    }

    // Deletes a task, which moried refuses while anything is under it: its subtasks would be
    // left with nothing to say what they were part of.
    async function removeTask(path: string, version?: string): Promise<void> {
        await whileSignedIn(() => api.deleteTask(path, version));
        await patchEntries((entries) => entries.filter((entry) => entry.path !== path));
    }

    // Each file's form field, "success" or "error", and for an error why moried refused it.
    async function upload(formData: FormData): Promise<[string, string, string | null][]> {
        const res = await whileSignedIn(async () => {
            // Asked first, for the 401 of an expired session: moried refuses the upload itself before
            // it has read the files, and Firefox gives one of some megabytes, still being sent by
            // then, as a connection reset, which says nothing of the session.
            await api.getHeadCommitId();
            return api.uploadFiles(formData);
        });
        invalidate();
        return res.data;
    }

    // A single file's listing entry, without the caller having to hold the whole list.
    //
    // Rendering one image should not cost the whole listing. When the persisted rows already
    // describe HEAD, one row answers it; only a genuinely stale cache falls back to the full
    // listing.
    async function entry(path: string): Promise<ListEntry2 | undefined> {
        if (validatedCommitIdRef.value !== null) {
            return entryMap.get(path);
        }

        const head = await api.getHeadCommitId().catch(() => null);
        if (head !== null) {
            const cached = await readEntryAt<ListEntry2>(head, path);
            if (cached !== null) {
                return cached;
            }
            // Absent from a cache that is current means the file does not exist, but fall
            // through rather than assert it: a cache of another commit, or one that failed to
            // open, reads the same way.
        }

        const entries = await list();
        return entries.find((candidate) => candidate.path === path);
    }

    // Full-text search is answered by the backend against HEAD, so it is not cached.
    async function search(request: SearchRequest, signal?: AbortSignal): Promise<SearchResponse> {
        const res = await api.searchNotes(request, signal);
        return res.data;
    }

    function searchStatus(signal?: AbortSignal): Promise<SearchStatusResponse> {
        return api.getSearchStatus(signal);
    }

    function searchImages(signal?: AbortSignal): Promise<ImageSearchReport> {
        return api.getSearchImages(signal);
    }

    function indexing(signal?: AbortSignal): Promise<IndexingResponse> {
        return api.getIndexing(signal);
    }

    // Whether a path is taken, asked of the repository rather than of the listing so that a
    // stale listing cannot report a free path as taken or vice versa.
    function exists(path: string): Promise<boolean> {
        return api.noteExists(path);
    }

    return {
        // Getters. `computed` keeps them read-only, so a consumer cannot assign over the
        // shared listing — the constraint this store exists to enforce.
        entries: computed(() => entriesRef.value),
        commitId: computed(() => validatedCommitIdRef.value),
        /// The schema moried listed the files under, which can change while `commitId` does not;
        /// `undefined` from a moried too old to say one.
        schema: computed(() => listedSchemaRef.value),
        isLoading: computed(() => isLoadingRef.value),
        error: computed(() => errorRef.value),
        /// The version the listing gives a file, `undefined` for one it does not hold.
        versionOf: (path: string): string | undefined => versions.value.get(path),

        // Actions
        list,
        refresh,
        entry,
        read,
        readVersion,
        writeChecked,
        writeNote,
        write,
        rename,
        moveNote,
        moveTask,
        changePlans,
        changeTable,
        tableProblems,
        removeTask,
        changeTask,
        createTasks,
        remove,
        upload,
        search,
        searchStatus,
        searchImages,
        indexing,
        exists,
        invalidate,
        clear,
        clearPersisted,
    };
});
