import { urgencyOf, mostUrgent, type Urgency } from '@/urgency';
import { useTaskSettingsStore } from '@/stores/taskSettings';
import { useZoneStore } from '@/stores/zone';
import { onScopeDispose, ref, computed } from 'vue';
import { defineStore } from 'pinia';
import axios from 'axios';

import { type TaskWritten, refusalOf, type UUID } from '@/api';
import {
    ancestors,
    childNodes,
    descendants,
    flatten,
    nodesOf,
    toNestedForest,
} from '@/forest';
import { buildPathForest } from '@/path-forest';
import { type TaskChange, changeOf, withoutBlanks } from '@/task';
import { taskOfNote } from '@/api/task';
import type { Status, Task } from '@/task';
import {
    TASKS_DIR,
    buildTaskPath,
    childTaskPath,
    inStatusOrder,
    taskDirectoryOf,
    taskPolicy,
} from '@/task-forest';
import type { TaskMetadata, TaskNode, TaskTreeItem } from '@/task-forest';
import { useEntrySubset } from '@/composables/entrySubset';
import { useFilesStore } from '@/stores/files';
import { tagsOf } from '@/tags';

// The task forest, derived from the file listing rather than fetched.
//
// Tasks are files under `.tasks/`, so the forest is a pure function of entries the files store
// already holds, syncs incrementally and caches in IndexedDB. Deriving it rather than fetching it
// from `/v2/tasks?format=tree` removes a second, non-incremental listing *and* the class of bug
// that came with it: this store keeps no local copy of the forest, so there is nothing a server
// response can contradict. A task created here appears the moment the write is visible in the
// listing, and cannot be erased by a response describing an earlier commit.

// A save that landed, though the listing could not be brought to show it. No failed save: one tried
// again would be checked against the version read before it, find this one there, and be refused
// as a change made elsewhere. `written` is the note the save left, as `save` resolves to, and `unread`
// what does not show it.
export class SavedUnlisted extends Error {
    constructor(readonly written: TaskWritten | undefined, cause: unknown, unread = 'the task list') {
        super(
            `${unread} could not be refreshed: ${cause instanceof Error ? cause.message : String(cause)}`,
            { cause },
        );
        this.name = 'SavedUnlisted';
    }
}

// Waits for `write`, and gives what it could not be brought to show, for a caller with more to do once
// it has landed. Anything else it rejects with is thrown on.
export async function unlistedOf(write: Promise<unknown>): Promise<SavedUnlisted | null> {
    try {
        await write;
        return null;
    }
    catch (error) {
        if (error instanceof SavedUnlisted) {
            return error;
        }
        throw error;
    }
}

// The titles a task's row in a list names it by.
export interface RowTitles {
    own: string;
    // Of the tasks above it, root first.
    ancestors: string[];
}

function toItem(node: TaskNode, children: TaskTreeItem[] | undefined): TaskTreeItem {
    return children === undefined ? { ...node } : { ...node, children };
}

export const useTasksStore = defineStore('tasks', () => {
    const files = useFilesStore();
    const taskSettings = useTaskSettingsStore();
    const zones = useZoneStore();
    const now = ref(Date.now());
    const timer = setInterval(() => { now.value = Date.now(); }, 60_000);
    onScopeDispose(() => clearInterval(timer));
    const subset = useEntrySubset(TASKS_DIR);

    const forest = computed(() => buildPathForest(subset.entries.value, TASKS_DIR, taskPolicy));

    const pathToUuid = computed(() => {
        const index = new Map<string, UUID>();
        for (const node of forest.value.byId.values()) {
            index.set(node.path, node.id);
        }
        return index;
    });

    function node(id: string): TaskNode | undefined {
        return forest.value.byId.get(id);
    }

    function childrenOf(id: string): TaskNode[] {
        return childNodes(forest.value, id);
    }

    function parentOf(id: string): string | null {
        return forest.value.byId.get(id)?.parent ?? null;
    }

    // The tasks above one, root first.
    //
    // Given `below`, only the ones under it: a list of `below`'s descendants shows `below` and
    // everything above it on every item alike. A `below` the task is not under keeps them all.
    function ancestorsOf(id: string, below?: string): TaskNode[] {
        const chain = nodesOf(forest.value, ancestors(forest.value, id).reverse());
        const belowIndex = chain.findIndex((node) => node.id === below);
        return chain.slice(belowIndex + 1);
    }

    // The titles a task's row in a list draws: its own, and those of the tasks above it under
    // `below`, as `ancestorsOf` takes them, a task without one drawn as Untitled. A search of the
    // list matches these, so that what it finds a row by is drawn on the row.
    function rowTitles(task: TaskNode, below?: string): RowTitles {
        return {
            own: task.title || 'Untitled',
            ancestors: ancestorsOf(task.uuid, below).map((node) => node.title || 'Untitled'),
        };
    }

    function idByPath(path: string): UUID | undefined {
        return pathToUuid.value.get(path);
    }

    function flattenDescendants(id: UUID): TaskNode[] {
        return nodesOf(forest.value, descendants(forest.value, id));
    }

    // Every task's own urgency, worked out in one pass. It changes only with the listing, the
    // settings, the zone and the minute, but each row of the task tree asks again whenever the
    // tree re-renders.
    const ownUrgencies = computed(() => {
        const zone = zones.zone;
        const byId = new Map<string, Urgency>();
        for (const task of forest.value.byId.values()) {
            byId.set(task.id, urgencyOf(task.metadata?.task ?? {}, task.metadata?.tags ?? [], taskSettings.settings, now.value, zone));
        }
        // What an id the listing no longer holds has: no task, so no dates.
        const none = urgencyOf({}, [], taskSettings.settings, now.value, zone);
        return { byId, none };
    });

    function ownUrgency(id: string): Urgency {
        const { byId, none } = ownUrgencies.value;
        return byId.get(id) ?? none;
    }

    function urgency(id: string, own = ownUrgency(id), status = node(id)?.metadata?.task?.status?.kind): Urgency {
        if (status === 'done' || status === 'canceled') {
            return own;
        }
        const descendants = flattenDescendants(id).filter((task) => !['done', 'canceled'].includes(task.metadata?.task?.status?.kind ?? ''));
        const highest = mostUrgent([own, ...descendants.map((task) => ownUrgency(task.uuid))]);
        return { ...highest, actionable: own.actionable, short_window: own.short_window };
    }

    function progress(id: string): number | undefined {
        if (childrenOf(id).length === 0) {
            return undefined;
        }
        const leaves = flattenDescendants(id).filter((task) => childrenOf(task.uuid).length === 0);
        const counted = leaves.filter((task) => task.metadata?.task?.status?.kind !== 'canceled');
        return counted.length > 0 ? counted.filter((task) => task.metadata?.task?.status?.kind === 'done').length / counted.length * 100 : 0;
    }

    // Each task by the directory its file covers, the first where two claim one, as the forest
    // takes them.
    const byCover = computed(() => {
        const index = new Map<string, TaskNode>();
        for (const node of forest.value.byId.values()) {
            const cover = taskDirectoryOf(node.path);
            if (cover !== null && !index.has(cover)) {
                index.set(cover, node);
            }
        }
        return index;
    });

    // The task one at `path` sits under, by the forest's own rule, whether or not the listing holds
    // `path` yet: the task whose file covers the directory `path` is in. `undefined` at the top.
    function parentAt(path: string): TaskNode | undefined {
        return byCover.value.get(path.slice(0, path.lastIndexOf('/')));
    }

    // Where the task `id` belongs under `parent`, or at the top for `null`: in the directory the
    // parent's file covers, where the forest looks for its children. A task created there and one
    // moved there land in the same directory.
    //
    // Not a directory per ancestor the forest gives the parent: a parent whose own parent's file is
    // gone is re-rooted and has none, though its file still sits in that parent's directory.
    function pathUnder(parent: UUID | null, id: UUID): string {
        if (parent === null) {
            return buildTaskPath([], id);
        }
        const node = forest.value.byId.get(parent);
        if (node === undefined) {
            throw new Error(`Cannot place a task under an unknown task: ${parent}`);
        }
        return childTaskPath(node.path, node.uuid, id);
    }

    // The parent the task `id` moves to when dropped on the task tree's row `target`: the task
    // dropped on. `undefined` where the drop would change nothing or cannot be made: on the task
    // itself or one under it, or on the parent it has. No row stands for the top, so a task goes
    // there from the editor's parent dialog.
    function parentForDrop(id: UUID, target: string): UUID | null | undefined {
        const current = forest.value.byId.get(id);
        if (current === undefined) {
            return undefined;
        }
        if (!forest.value.byId.has(target)) {
            return undefined;
        }
        if (target === id || target === current.parent || descendants(forest.value, id).includes(target)) {
            return undefined;
        }
        return target;
    }

    // --- Mutations. Server first, then wait for the listing to show the result. ---

    // What moried said of a change or a creation it refused, as an error to show; anything else
    // as it came.
    function refused(error: unknown): unknown {
        const why = refusalOf(error);
        return why === undefined ? error : new Error(why, { cause: error });
    }

    // Resolves to the note it left, as moried wrote it, and its version: the editor's next save is
    // made of that, and names what differs from it. Rejects with `SavedUnlisted` when it wrote, but
    // the listing could not be refreshed.
    //
    // moried writes the note: a new task whole, and of one read from a note only what the editor
    // changed (`changeOf`), in place, so a save cannot rewrite what the reader did not touch.
    async function save(task: Task, path: string): Promise<TaskWritten | undefined> {
        let written: TaskWritten | undefined;
        // Named as a change of the note it was read from. The editor stays open after a save, so
        // the note can move on while it is -- completed through MCP, its dates set on another
        // device -- and moried makes the change of the note as it stands only where what it changes
        // is as it was read: a change elsewhere to anything else stays, and one to what it changes
        // is not undone unannounced. A note read without a version names one no note has, and is
        // refused whatever happened since rather than changed unchecked, its reader told so, unless
        // the note already says all the save changes, which writes nothing. A task not read from a
        // note is a new one, made only where there is none: a read that failed leaves the editor
        // holding no task, and offering to create one over the note it could not read.
        try {
            if (task.source === undefined) {
                const created = await files.createTasks([{ path, task: changeOf(undefined, task) }]);
                written = created.tasks[0];
            }
            else {
                const before = await taskOfNote(path, task.source, task.etag);
                const changed = await files.changeTask(path, task.etag ?? 'absent', changeOf(before, task));
                written = changed.task;
            }
        }
        catch (error) {
            // Refused whatever happened since, so it says that rather than claim a change elsewhere
            // that need not have been, as a view drawn without a version does (`refusedAsListed`).
            if (axios.isAxiosError(error) && error.response?.status === 412 && task.source !== undefined && task.etag === undefined) {
                throw new Error(
                    'The task was opened without the version it was read at, so this save could not '
                        + 'be checked against it and was not made. Copy anything you want to keep, '
                        + 'then close it and open it again.',
                    { cause: error },
                );
            }
            if (axios.isAxiosError(error) && error.response?.status === 412) {
                throw new Error(
                    'What this changes was changed elsewhere too since the task was opened. Copy '
                        + 'anything you want to keep, then close it and open it again.',
                    { cause: error },
                );
            }
            // moried finds no note where the task was read: it was moved, renamed or deleted
            // elsewhere since. The editor is left open on what was typed rather than following the
            // task, which a deletion would close it on.
            if (axios.isAxiosError(error) && error.response?.status === 404 && task.source !== undefined) {
                throw new Error(
                    'The task was moved, renamed or deleted elsewhere since it was opened, so it was '
                        + 'not saved. Copy anything you want to keep, then close it and open it again.',
                    { cause: error },
                );
            }
            throw refused(error);
        }
        try {
            await subset.settle(path, true);
        }
        catch (error) {
            throw new SavedUnlisted(written, error);
        }
        return written;
    }

    // Make new tasks, each after the one it sits under, and wait for the listing to hold them
    // all. moried makes them in one commit or makes none, so a failure leaves nothing half made.
    // Rejects with `SavedUnlisted` when they were made, but the listing could not be refreshed: a
    // caller offering them to be made again would make every one of them twice.
    async function createAll(tasks: readonly { path: string; task: TaskChange }[]): Promise<void> {
        if (tasks.length === 0) {
            return;
        }
        try {
            await files.createTasks(tasks);
        }
        catch (error) {
            throw refused(error);
        }
        // The listing is of a commit, so the one holding the last task holds the rest.
        try {
            await subset.settle(tasks[tasks.length - 1].path, true);
        }
        catch (error) {
            throw new SavedUnlisted(undefined, error);
        }
    }

    // A change of what a view listed, made of `version`, refused for what happened since the view
    // was drawn: `what` changed since (412), or the task left the path the view drew it at (404),
    // moved, renamed or deleted elsewhere. The listing is taken again, so the view shows it as it
    // is, and the reader is told; after a move, a change made again names the path the task is at
    // now. A view drawn without a version is refused whatever happened since, short of the note
    // already saying all the change does, so it says that rather than claim a change elsewhere
    // that need not have been.
    async function refusedAsListed(error: unknown, what: string, version: string | undefined): Promise<unknown> {
        const status = axios.isAxiosError(error) ? error.response?.status : undefined;
        if (status !== 412 && status !== 404) {
            return refused(error);
        }
        await subset.refresh().catch(() => undefined);
        let why: string;
        if (status === 404) {
            // Of `what` alone: the Plan view records the work before it completes the task.
            why = `${what} was left as it is: the task was moved, renamed or deleted elsewhere since `
                + 'this was drawn. The tasks are shown as they are now.';
        }
        else if (version === undefined) {
            why = `${what} was left as it is: this was drawn from a listing too old to say which `
                + 'version of the task it showed, so the change could not be checked against it. It '
                + 'is shown as it is now, for the change to be made again.';
        }
        else {
            why = `${what} was changed elsewhere since this was drawn, so it was left as it is, `
                + 'and is shown as it is now.';
        }
        return new Error(why, { cause: error });
    }

    // Change the status alone, of `version`, the one the view drew the task at (`TaskNode.version`).
    // A board or the Plan view changes what it lists rather than a note it read, so it names that,
    // and moried makes the change only while what it sets is as the view showed it: a status set
    // elsewhere is not undone by a drop made of an older listing, nor a task completed twice, while
    // a change elsewhere to anything else is no bar. Taken when the view drew the task rather than
    // when the change is sent, since the listing can be taken again in between -- whenever the
    // window comes back to the view, while a drop's fields are filled in -- and hold a change the
    // reader has not seen. A listing from a moried too old to carry one gives none, and a change
    // made once a newer one answers -- deployed while the view was open -- names a version no note
    // has, which moried refuses as it refuses one of a task changed since, rather than make it
    // unchecked: the reader is told why, and the listing taken again carries one. moried replaces
    // the status and nothing else, and commits nothing for a note that already says so.
    async function setStatus(path: string, status: Status, version: string | undefined): Promise<void> {
        try {
            await files.changeTask(path, version ?? 'absent', { status: withoutBlanks(status) });
        }
        catch (error) {
            throw await refusedAsListed(error, 'Its status', version);
        }
        // The note is listed before the write as after it, so its path shows nothing: the status
        // the listing gives it does. Returning before that would let a caller drawing the task in
        // its new column meanwhile hand it back to a listing that still has it in the old one.
        await listed(path, (task) => task?.status?.kind === status.kind);
    }

    // Change the estimate alone, of the version the view drew, as `setStatus` changes the status:
    // the Plan view corrects one where the task is planned, as the work left turns out longer or
    // shorter than it was thought.
    async function setEstimate(path: string, estimate: string, version: string | undefined): Promise<void> {
        try {
            await files.changeTask(path, version ?? 'absent', { estimate });
        }
        catch (error) {
            throw await refusedAsListed(error, 'Its estimate', version);
        }
        await listed(path, (task) => task?.estimate === estimate);
    }

    // Waits for the listing to show a change just made of the task at `path`, which `shows` tells
    // by what the listing gives of it. Rejects with `SavedUnlisted` where it could not be
    // refreshed: the change is made, and the views go on showing the task as it was.
    async function listed(path: string, shows: (task: TaskMetadata['task']) => boolean): Promise<void> {
        try {
            await subset.settle(path, (entry) => shows((entry.metadata as TaskMetadata | null)?.task));
        }
        catch (error) {
            throw new SavedUnlisted(undefined, error);
        }
    }

    // Only a task with nothing under it. Its subtasks live in the directory it names, which
    // deleting its file leaves behind: they would be drawn at the top of the tree, with nothing to
    // say what they were part of. moried refuses one, as it does for the `delete_task` tool, and
    // of the repository as it stands: a view left open syncs only as it mounts, and a subtask
    // added since, through MCP or on another device, is not in the listing it holds. Asked once
    // any move is done, as a move still under way may be about to change the task's path.
    //
    // With a `version`, as the editor has of the task it shows, only that version is deleted: one
    // saved since holds a change its reader has not seen. The editor names `absent` for a task read
    // without one, which moried refuses whatever happened since. A deletion from a list names none.
    async function remove(path: string, version?: string): Promise<boolean> {
        await renaming;
        try {
            await files.removeTask(path, version);
        }
        catch (error) {
            // Refused whatever happened since, so it says that rather than claim a change elsewhere
            // that need not have been, as a save of such a task does.
            if (axios.isAxiosError(error) && error.response?.status === 412 && version === 'absent') {
                throw new Error(
                    'The task was opened without the version it was read at, so this deletion could '
                        + 'not be checked against it and was not made. Close it and open it again, and '
                        + 'delete it then if it should still go.',
                    { cause: error },
                );
            }
            if (axios.isAxiosError(error) && error.response?.status === 412) {
                throw new Error('The task changed elsewhere since it was opened. Open it again, and delete it then if it should still go.', { cause: error });
            }
            const why = refusalOf(error);
            if (why !== undefined) {
                throw new Error(why, { cause: error });
            }
            throw error;
        }
        await afterPatch(path, false);
        return true;
    }

    // Waits for the listing moried gives after a deletion or a move, which the files store has made
    // in the listing here already. So one that cannot be had leaves nothing to say: the task is shown
    // where it went, or gone, and failing here would tell its reader that it was not moved or deleted.
    async function afterPatch(path: string, there: boolean): Promise<void> {
        await subset.settle(path, there).catch(() => undefined);
    }

    // Move a task and everything under it.
    //
    // The hierarchy is the directory layout, so a move renames the task's file and every file in
    // its directory. moried lays the move out and makes it in one commit, as it does for the
    // `move_task` tool, so a move is the same whichever asks, and is made whole or not at all.
    //
    // Moves run one at a time, each once the one before is done. A move names the task and its new
    // parent by their paths, read from the forest, and one still under way may be about to change
    // either. Each move is in the listing this store reads as soon as it is done, so the next
    // need not wait for a sync to show it too.
    let renaming: Promise<unknown> = Promise.resolve();

    function move(id: UUID, newParent: UUID | null): Promise<void> {
        const renamed = renaming.then(() => renameSubtree(id, newParent));
        renaming = renamed.catch(() => undefined);
        return renamed.then((path) => path === null ? undefined : afterPatch(path, true));
    }

    // Asks moried for a move, and gives the task's new path, or null for a move that changes
    // nothing. What it would refuse anyway is refused here first where the forest shows it, to
    // say so in the tree's own words.
    async function renameSubtree(id: UUID, newParent: UUID | null): Promise<string | null> {
        const current = forest.value.byId.get(id);
        if (current === undefined) {
            throw new Error(`Cannot move an unknown task: ${id}`);
        }
        if (current.parent === newParent) {
            return null;
        }
        if (newParent !== null && descendants(forest.value, id).includes(newParent)) {
            throw new Error('A task cannot be moved under one of its own descendants.');
        }
        const parent = newParent === null ? undefined : forest.value.byId.get(newParent);
        if (newParent !== null && parent === undefined) {
            throw new Error(`Cannot place a task under an unknown task: ${newParent}`);
        }
        const renames = await files.moveTask(current.path, parent?.path ?? null);
        return renames[0]?.[1] ?? null;
    }

    const allTasks = computed<TaskNode[]>(() => flatten(forest.value));

    // What a task's fields offer to fill in, most used first: the tags and the waiting-for
    // contacts the tasks already carry.
    const knownTags = computed<[string, number][]>(() => {
        const tagCounts = new Map<string, number>();
        for (const node of allTasks.value) {
            for (const tag of tagsOf(node.metadata)) {
                tagCounts.set(tag, (tagCounts.get(tag) ?? 0) + 1);
            }
        }
        return Array.from(tagCounts)
            .sort(([_tag1, count1], [_tag2, count2]) => count2 - count1);
    });

    const knownContacts = computed<[string, number][]>(() => {
        const contactCounts = new Map<string, number>();
        for (const node of allTasks.value) {
            const status = node.metadata?.task?.status;
            const contact = status?.kind === 'waiting' ? status.contact : undefined;
            if (contact && contact.trim() !== '') {
                contactCounts.set(contact, (contactCounts.get(contact) ?? 0) + 1);
            }
        }
        return Array.from(contactCounts)
            .sort(([_contact1, count1], [_contact2, count2]) => count2 - count1);
    });

    return {
        // === Getters ===
        isLoaded: computed(() => subset.hasLoadedOnce.value),
        isLoading: computed(() => files.isLoading),
        hasData: computed(() => forest.value.byId.size > 0),

        // The forest as the task tree, and every dialog choosing a parent, draws it: in the order
        // the statuses give, where the lists take the forest's own.
        tree: computed<TaskTreeItem[]>(() => {
            const ordered = inStatusOrder(forest.value);
            return toNestedForest(ordered, ordered.roots, toItem);
        }),

        allTasks,
        knownTags,
        knownContacts,

        // === Actions ===
        node,
        urgency,
        now,
        ownUrgency,
        progress,
        childrenOf,
        parentOf,
        ancestorsOf,
        rowTitles,
        idByPath,
        parentAt,
        pathUnder,
        parentForDrop,
        flattenDescendants,

        init: subset.init,
        refresh: subset.refresh,
        save,
        createAll,
        setStatus,
        setEstimate,
        remove,
        move,
    };
});
