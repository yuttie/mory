import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';

import type { ListEntry2 } from '@/api';

// One IndexedDB, shared by every store created here as it is by every tab of an origin. A write
// can be held open, to land a mutation while a sync is persisting what it fetched, and another
// tab can be made to act just before the rows are read.
const idb = {
    // As idb.ts records it: `undefined` before any listing, `null` after a logout.
    commit: undefined as string | null | undefined,
    schema: undefined as number | undefined,
    rows: new Map<string, ListEntry2>(),
    hold: null as Promise<void> | null,
    // Set once a write has reached the hold.
    held: false,
    beforeRead: null as (() => Promise<void>) | null,
};
async function beforeRead(): Promise<void> {
    const act = idb.beforeRead;
    idb.beforeRead = null;
    await act?.();
}
vi.mock('@/idb', () => ({
    readCacheBase: async () => ({ commit: idb.commit, schema: idb.schema }),
    // As idb.ts reads them: with the commit they describe, in one transaction.
    readEntriesAt: async (commit: string) => {
        await beforeRead();
        return idb.commit === commit ? Array.from(idb.rows.values()) : null;
    },
    readEntryAt: async (commit: string, path: string) => idb.commit === commit ? idb.rows.get(path) ?? null : null,
    // As idb.ts writes one: only over the commit recorded when it was asked for.
    replaceEntries: async (
        base: string | null | undefined,
        commit: string,
        entries: ListEntry2[],
        schema?: number,
    ) => {
        idb.held = idb.hold !== null;
        await idb.hold;
        if (idb.commit !== base) {
            return;
        }
        idb.rows = new Map(entries.map((entry) => [entry.path, entry]));
        idb.commit = commit;
        idb.schema = schema;
    },
    // As idb.ts writes one: only onto the rows of the commit it was computed from, forgetting
    // their schema if the delta was listed under another.
    applyEntryDelta: async (
        base: string,
        commit: string,
        changed: ListEntry2[],
        deleted: string[],
        schema?: number,
    ) => {
        idb.held = idb.hold !== null;
        await idb.hold;
        if (idb.commit !== base) {
            return;
        }
        for (const path of deleted) {
            idb.rows.delete(path);
        }
        for (const entry of changed) {
            idb.rows.set(entry.path, entry);
        }
        idb.commit = commit;
        if (idb.schema !== schema) {
            idb.schema = undefined;
        }
    },
    clearEntries: async () => {
        idb.rows.clear();
        idb.commit = null;
        idb.schema = undefined;
    },
}));

// The backend: every commit's listing, answering `since` with what changed as moried does, but
// only to a listing of its own schema. `undefined` is a moried too old to say one, which answers
// `since` whatever schema comes with it.
const history = new Map<string, Map<string, ListEntry2>>();
let head = '';
let servedSchema: number | undefined = 5;

function entry(path: string): ListEntry2 {
    return {
        path,
        size: 1,
        mime_type: 'text/markdown',
        metadata: null,
        title: path,
        time: '2026-01-01T00:00:00+00:00',
    };
}

function commit(change: (files: Map<string, ListEntry2>) => void): void {
    const next = new Map(history.get(head));
    change(next);
    head = `C${history.size + 1}`;
    history.set(head, next);
}

vi.mock('@/api', () => ({
    getEntries: async (since?: string, schema?: number) => {
        const now = history.get(head)!;
        const deltaServed = servedSchema === undefined || schema === servedSchema;
        const before = since === undefined || !deltaServed ? undefined : history.get(since);
        if (before === undefined) {
            return { kind: 'full', commit: head, head, schema: servedSchema, entries: Array.from(now.values()) };
        }
        return {
            kind: 'delta',
            commit: head,
            head,
            schema: servedSchema,
            base: since,
            changed: Array.from(now.values()).filter((candidate) =>
                JSON.stringify(before.get(candidate.path)) !== JSON.stringify(candidate)),
            deleted: Array.from(before.keys()).filter((path) => !now.has(path)),
        };
    },
    addNote: async (path: string) => {
        commit((files) => files.set(path, entry(path)));
    },
    deleteNote: async (path: string) => {
        commit((files) => files.delete(path));
        return { data: true };
    },
    moveNote: async (path: string, folder: string) => {
        const directory = folder === '' ? '' : `${folder}/`;
        const old = path.replace(/\.md$/, '');
        const renames: [string, string][] = [];
        commit((files) => {
            for (const from of Array.from(files.keys())) {
                if (from === path || from.startsWith(`${old}/`)) {
                    const to = directory + from.slice(path.lastIndexOf('/') + 1);
                    files.delete(from);
                    files.set(to, entry(to));
                    renames.push([from, to]);
                }
            }
        });
        return renames;
    },
}));

import { useFilesStore } from '@/stores/files';

function newTab(): ReturnType<typeof useFilesStore> {
    setActivePinia(createPinia());
    return useFilesStore();
}

const paths = (entries: readonly ListEntry2[]) => entries.map((candidate) => candidate.path).sort();

beforeEach(() => {
    idb.commit = undefined;
    idb.schema = undefined;
    idb.rows = new Map();
    idb.hold = null;
    idb.held = false;
    idb.beforeRead = null;
    history.clear();
    servedSchema = 5;
    head = 'C1';
    history.set(head, new Map([['a.md', entry('a.md')]]));
});

describe('the files store', () => {
    // A page loaded while a deploy was replacing moried listed the old one's rows, under no
    // schema. The new moried says what it lists of files whose content did not change, which no
    // delta would carry, so the rows are replaced whole once, and deltas follow from there.
    it('replaces a listing taken under another schema rather than patching it', async () => {
        servedSchema = undefined;
        const before = { ...entry('a.md'), time: '2020-01-01T00:00:00+00:00' };
        history.set(head, new Map([['a.md', before]]));
        await newTab().list();
        expect(idb.schema).toBeUndefined();

        servedSchema = 5;
        history.set(head, new Map([['a.md', entry('a.md')]]));
        const tab = newTab();
        expect((await tab.list()).find((candidate) => candidate.path === 'a.md')?.time)
            .toBe('2026-01-01T00:00:00+00:00');
        expect(idb.rows.get('a.md')?.time).toBe('2026-01-01T00:00:00+00:00');
        expect(idb.schema).toBe(5);

        commit((files) => files.set('c.md', entry('c.md')));
        const response = await (await import('@/api')).getEntries(idb.commit ?? undefined, idb.schema);
        expect(response.kind).toBe('delta');
    });

    // A tab open across a deploy holds the old moried's listing, and another tab took the new
    // one's whole at the same commit. The deltas after it name only the files whose content
    // changed, so applied to this tab's own listing they left it the old times of all the rest.
    it('takes in a listing another tab took under a new schema', async () => {
        servedSchema = undefined;
        history.set(head, new Map([['a.md', { ...entry('a.md'), time: '2020-01-01T00:00:00+00:00' }]]));
        const tab = newTab();
        await tab.list();

        servedSchema = 5;
        history.set(head, new Map([['a.md', entry('a.md')]]));
        await newTab().list();
        expect(idb.schema).toBe(5);

        await tab.write('c.md', '# C');
        const listed = await tab.list();
        expect(listed.find((candidate) => candidate.path === 'a.md')?.time)
            .toBe('2026-01-01T00:00:00+00:00');
        expect(paths(listed)).toEqual(['a.md', 'c.md']);
    });

    // A deploy rolled back to a moried from before the schema, which patched the rows with what
    // it says of the files it named. The moried after it says otherwise of them, and no delta of
    // its own would name them again.
    it('replaces a listing a moried too old to say its schema patched', async () => {
        const tab = newTab();
        await tab.list();
        expect(idb.schema).toBe(5);

        servedSchema = undefined;
        commit((files) => files.set('c.md', { ...entry('c.md'), time: '2020-01-01T00:00:00+00:00' }));
        expect(paths(await tab.refresh())).toEqual(['a.md', 'c.md']);

        servedSchema = 5;
        history.set(head, new Map([...history.get(head)!, ['c.md', entry('c.md')]]));
        expect((await tab.refresh()).find((candidate) => candidate.path === 'c.md')?.time)
            .toBe('2026-01-01T00:00:00+00:00');
        expect(idb.rows.get('c.md')?.time).toBe('2026-01-01T00:00:00+00:00');
        expect(idb.schema).toBe(5);
    });

    // A deploy of moried alone can say something new of the same commit, which what was worked out
    // from its listing before must not stand for.
    it('names the schema its listing was served under, at the same commit too', async () => {
        const tab = newTab();
        await tab.list();
        expect(tab.schema).toBe(5);
        servedSchema = 6;
        await tab.refresh();
        expect(tab.commitId).toBe('C1');
        expect(tab.schema).toBe(6);
        servedSchema = undefined;
        await tab.refresh();
        expect(tab.schema).toBeUndefined();
        servedSchema = 6;
        await tab.refresh();
        await tab.clear();
        expect(tab.schema).toBeUndefined();
    });

    // Every consumer derives from the one array, so a new array of the same entries makes all of
    // them work everything out again: over Home, that froze the page at each sync.
    it('keeps the listing it holds when a sync brings no change', async () => {
        const tab = newTab();
        const listed = await tab.list();

        expect(await tab.refresh()).toBe(listed);
        expect(tab.entries).toBe(listed);
        expect(tab.commitId).toBe(head);
    });

    // A commit that changes no file still moves the base the next sync asks from.
    it('keeps the listing across a commit that changes no file', async () => {
        const tab = newTab();
        const listed = await tab.list();

        commit(() => undefined);
        expect(await tab.refresh()).toBe(listed);
        expect(tab.commitId).toBe(head);
        expect(idb.commit).toBe(head);
    });

    it('publishes a sync that brings a change', async () => {
        const tab = newTab();
        const listed = await tab.list();

        commit((files) => files.set('c.md', entry('c.md')));
        const refreshed = await tab.refresh();
        expect(refreshed).not.toBe(listed);
        expect(tab.entries).toBe(refreshed);
        expect(paths(refreshed)).toEqual(['a.md', 'c.md']);
        expect(paths(listed)).toEqual(['a.md']);
    });

    // The rows of another tab's sync describe a commit this tab's listing never reached, so they
    // are published even when nothing changed after them.
    it('publishes what another tab synced though nothing changed since', async () => {
        const tabA = newTab();
        const tabB = newTab();
        const listed = await tabB.list();
        await tabA.write('b.md', '# B');
        await tabA.list();

        const refreshed = await tabB.refresh();
        expect(refreshed).not.toBe(listed);
        expect(paths(refreshed)).toEqual(['a.md', 'b.md']);
    });

    // Another tab's sync moves the shared rows on to a commit this tab's listing never reached. A
    // delta from there applied to this tab's own listing loses whatever happened in between.
    it('takes in what another tab synced before it', async () => {
        const tabA = newTab();
        const tabB = newTab();
        expect(paths(await tabA.list())).toEqual(['a.md']);
        expect(paths(await tabB.list())).toEqual(['a.md']);

        await tabA.write('b.md', '# B');
        expect(paths(await tabA.list())).toEqual(['a.md', 'b.md']);
        expect(idb.commit).toBe(head);

        expect(paths(await tabB.refresh())).toEqual(['a.md', 'b.md']);
        expect(tabB.commitId).toBe(head);
    });

    // A rename or delete patches the listing while a sync is still writing what it fetched; the
    // sync must not then put the older listing back and call it current.
    it('does not call a listing current that a mutation overtook while it was persisted', async () => {
        const tab = newTab();
        await tab.write('b.md', '# B');
        expect(paths(await tab.list())).toEqual(['a.md', 'b.md']);

        commit((files) => files.set('c.md', entry('c.md')));
        let release!: () => void;
        idb.hold = new Promise((resolve) => {
            release = resolve;
        });
        const syncing = tab.refresh();
        await vi.waitFor(() => expect(idb.held).toBe(true));
        await tab.remove('b.md');
        release();
        await syncing;

        expect(paths(tab.entries)).not.toContain('b.md');
        idb.hold = null;
        expect(paths(await tab.list())).toEqual(['a.md', 'c.md']);
        expect(tab.commitId).toBe(head);
    });

    // In the listing at once, without waiting for a sync to show them, as one rename is.
    it('lists the files of a move where they went as soon as it is made', async () => {
        const tab = newTab();
        await tab.write('a/x.md', '# X');
        await tab.write('b.md', '# B');
        expect(paths(await tab.list())).toEqual(['a.md', 'a/x.md', 'b.md']);

        expect(await tab.moveNote('a.md', 'b')).toEqual([['a.md', 'b/a.md'], ['a/x.md', 'b/a/x.md']]);

        expect(paths(tab.entries)).toEqual(['b.md', 'b/a.md', 'b/a/x.md']);
        expect(paths(await tab.refresh())).toEqual(['b.md', 'b/a.md', 'b/a/x.md']);
    });

    // A write patches nothing, only marks the listing stale, so it is the sync after that one
    // which brings the note in: called current, the listing persisted meanwhile would hide it.
    it('takes in a write that landed while a listing was persisted', async () => {
        const tab = newTab();
        expect(paths(await tab.list())).toEqual(['a.md']);

        commit((files) => files.set('c.md', entry('c.md')));
        let release!: () => void;
        idb.hold = new Promise((resolve) => {
            release = resolve;
        });
        const syncing = tab.refresh();
        await vi.waitFor(() => expect(idb.held).toBe(true));
        await tab.write('d.md', '# D');
        release();
        await syncing;

        idb.hold = null;
        expect(paths(await tab.list())).toEqual(['a.md', 'c.md', 'd.md']);
        expect(tab.commitId).toBe(head);
    });

    // Another tab persists a newer listing between this one reading the commit its rows describe
    // and reading the rows. Read apart, the rows of the newer commit took the older delta and were
    // called current at the older commit, and written back labelled with it.
    it('applies a delta only to the rows of the commit it was computed from', async () => {
        const tabA = newTab();
        const tabB = newTab();
        await tabA.write('b.md', '# B');
        expect(paths(await tabB.list())).toEqual(['a.md', 'b.md']);
        await tabA.write('x.md', '# X');
        expect(paths(await tabA.list())).toEqual(['a.md', 'b.md', 'x.md']);

        idb.beforeRead = async () => {
            await tabA.write('c.md', '# C');
            await tabA.list();
        };
        await tabB.refresh();

        expect(paths(tabB.entries)).toEqual(['a.md', 'b.md', 'c.md', 'x.md']);
        expect(tabB.commitId).toBe(head);
        expect(idb.commit).toBe(head);
        expect([...idb.rows.keys()].sort()).toEqual(['a.md', 'b.md', 'c.md', 'x.md']);
    });

    // Logging out clears the rows while a sync still holds what it read of them. Written onto the
    // cleared store, the delta left a commit ID over the delta's rows alone, which every later
    // sync then built on. The mock answers requests after the logout, as moried would not.
    it('leaves no delta written over rows a logout cleared', async () => {
        const tab = newTab();
        expect(paths(await tab.list())).toEqual(['a.md']);
        const other = newTab();
        await other.write('b.md', '# B');
        await other.list();

        idb.beforeRead = () => tab.clear();
        await tab.refresh().catch(() => undefined);

        // Whatever is persisted is the listing of the commit it is labelled with, or nothing.
        const labelled = typeof idb.commit === 'string' ? [...history.get(idb.commit)!.keys()] : [];
        expect([...idb.rows.keys()].sort()).toEqual(labelled.sort());
    });

    // A session that expires leaves the views under the login as they were, and one whose task went
    // from the listing would close it, with what was typed in it.
    it('keeps the listing in memory, and none stored, as a session expires', async () => {
        const tab = newTab();
        const listed = await tab.list();
        await tab.clearPersisted();
        expect(tab.entries).toBe(listed);
        expect(idb.rows.size).toBe(0);
        expect(idb.commit).toBeNull();
        // Nor is it taken as current by whoever logs in after.
        history.set('C2', new Map([['b.md', entry('b.md')]]));
        head = 'C2';
        expect(paths(await tab.list())).toEqual(['b.md']);
    });

    // Another tab logged out while this one's first listing was on its way, and its persisting
    // waited on that: written after the logout, the listing of a private repository outlived it.
    it('leaves no full listing written after a logout', async () => {
        const tab = newTab();
        let release!: () => void;
        idb.hold = new Promise((resolve) => {
            release = resolve;
        });
        const syncing = tab.list();
        await vi.waitFor(() => expect(idb.held).toBe(true));
        await newTab().clear();
        release();
        await syncing;

        expect(idb.rows.size).toBe(0);
        expect(idb.commit).toBeNull();
    });
});
