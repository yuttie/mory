import { IDBFactory, IDBKeyRange as FakeIDBKeyRange } from 'fake-indexeddb';
import YAML from 'yaml';
import { createPinia, setActivePinia } from 'pinia';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { EntriesResponse, ListEntry2, TaskWritten } from '@/api';
import type { Task, TaskChange } from '@/task';
import type { TaskMetadata, TaskTreeItem } from '@/task-forest';
import hierarchyFixtures from '../../../fixtures/urgency/hierarchy.json';

const apiMocks = vi.hoisted(() => ({
    getEntries: vi.fn<(since?: string) => Promise<EntriesResponse>>(),
    getHeadCommitId: vi.fn<() => Promise<string>>(async () => 'c0'),
    addNote: vi.fn<(path: string, content: string) => Promise<{ data: null }>>(
        async () => ({ data: null })),
    saveFileChecked: vi.fn<(path: string, content: string, expectedETag: string) => Promise<string | undefined>>(
        async () => undefined),
    renameNote: vi.fn<(path: string, name: string, dryRun?: boolean) => Promise<[string, string][]>>(
        async () => []),
    moveTask: vi.fn<(path: string, parent: string | null) => Promise<[string, string][]>>(async () => []),
    deleteNote: vi.fn<(path: string) => Promise<{ data: boolean }>>(async () => ({ data: true })),
    deleteTask: vi.fn<(path: string) => Promise<void>>(async () => undefined),
    changeTask: vi.fn<(path: string, version: string | undefined, change: TaskChange) => Promise<{ commit: string | null; task: TaskWritten }>>(
        async (path) => ({ commit: 'c', task: { path, version: '"v"', content: '' } })),
    createTasks: vi.fn<(tasks: readonly { path: string; task: TaskChange }[]) => Promise<{ commit: string; tasks: TaskWritten[] }>>(
        async () => ({ commit: 'c', tasks: [] })),
    // As the real one reads moried's reason from a refusal.
    refusalOf: (error: unknown) => {
        const response = (error as { response?: { status?: number; data?: unknown } } | null)?.response;
        return response?.status === 409 && typeof response.data === 'string' ? response.data : undefined;
    },
    getNote: vi.fn<(path: string) => Promise<{ data: string }>>(async () => ({ data: '' })),
    getFile: vi.fn<(path: string, etag?: string) => Promise<{ content: string | null; etag: string }>>(
        async () => ({ content: '', etag: '"v0"' })),
    uploadFiles: vi.fn<(form: FormData) => Promise<{ data: [string, string][] }>>(
        async () => ({ data: [] })),
    searchNotes: vi.fn<(pattern: string) => Promise<{ data: unknown[] }>>(
        async () => ({ data: [] })),
    noteExists: vi.fn<(path: string) => Promise<boolean>>(async () => false),
    getZone: vi.fn<() => Promise<string>>(async () => 'UTC'),
}));

vi.mock('@/api', () => apiMocks);

function uuid(n: number): string {
    return `${String(n).padStart(8, '0')}-0000-4000-8000-000000000000`;
}

interface Spec {
    path: string;
    tags?: string[];
    title?: string;
    day?: number;
    status?: string;
    contact?: string;
    deadline?: string;
}

function entry(spec: Spec): ListEntry2 {
    const metadata: TaskMetadata = {
        tags: spec.tags ?? [],
        task: {
            status: { kind: (spec.status ?? 'todo'), contact: spec.contact } as never,
            deadline: spec.deadline,
        },
    };
    return {
        path: spec.path,
        size: 1,
        mime_type: 'text/markdown',
        metadata: metadata as ListEntry2['metadata'],
        title: spec.title ?? spec.path,
        time: `2024-05-${String(spec.day ?? 1).padStart(2, '0')}T12:00:00+00:00`,
    };
}

// The repository the backend serves, plus the mutations the store issues against it. Writes and
// renames land in the listing immediately, so `settle` sees them on its first look -- unless
// `lag(n)` is called, after which the next `n` listings still describe the commit before the next
// write, as the backend's do while its cache catches up.
function repository(specs: Spec[]) {
    const files = new Map(specs.map((s) => [s.path, entry(s)]));
    let commit = 0;
    let lagging = 0;
    let behind: { commit: number; entries: ListEntry2[]; left: number } | null = null;

    apiMocks.getEntries.mockImplementation(async (): Promise<EntriesResponse> => {
        const served = behind ?? { commit, entries: [...files.values()], left: 0 };
        if (behind !== null && --behind.left === 0) {
            behind = null;
        }
        return { kind: 'full', commit: `c${served.commit}`, head: `c${commit}`, entries: served.entries };
    });
    const committing = () => {
        if (lagging > 0) {
            behind = { commit, entries: [...files.values()], left: lagging };
            lagging = 0;
        }
        commit += 1;
    };
    const write = (path: string, content: string) => {
        committing();
        // Listed with what the written frontmatter says, as the backend lists it.
        const metadata = YAML.parse(content.split(/^---$/m)[1] ?? '') ?? null;
        files.set(path, { ...(files.get(path) ?? entry({ path })), metadata });
    };
    apiMocks.addNote.mockImplementation(async (path: string, content: string) => {
        write(path, content);
        return { data: null };
    });
    // Unchecked, as `addNote` is: a test of the check makes the call refuse by itself.
    apiMocks.saveFileChecked.mockImplementation(async (path: string, content: string) => {
        write(path, content);
        return `"c${commit}"`;
    });
    // As moried changes a task, as far as the listing shows it: the status and the estimate are
    // what the store waits on.
    apiMocks.changeTask.mockImplementation(async (path: string, _version: string | undefined, change: TaskChange) => {
        const listed = files.get(path);
        if (listed === undefined) {
            throw { isAxiosError: true, response: { status: 404 } };
        }
        committing();
        const metadata = listed.metadata as TaskMetadata;
        files.set(path, {
            ...listed,
            title: change.title ?? listed.title,
            metadata: { ...metadata, task: {
                ...metadata.task,
                ...(change.status ? { status: change.status } : {}),
                ...(change.estimate ? { estimate: change.estimate } : {}),
            } } as ListEntry2['metadata'],
        });
        return { commit: `c${commit}`, task: { path, version: `"c${commit}"`, content: '' } };
    });
    // As moried makes tasks: all of them in one commit, or none where one is taken.
    apiMocks.createTasks.mockImplementation(async (tasks: readonly { path: string; task: TaskChange }[]) => {
        const taken = tasks.find(({ path }) => files.has(path));
        if (taken !== undefined) {
            throw { isAxiosError: true, response: { status: 409, data: `"${taken.path}" already exists.` } };
        }
        committing();
        for (const { path, task } of tasks) {
            files.set(path, {
                ...entry({ path, title: task.title }),
                metadata: { tags: task.tags ?? [], task: { status: task.status } } as ListEntry2['metadata'],
            });
        }
        return { commit: `c${commit}`, tasks: tasks.map(({ path }) => ({ path, version: `"c${commit}"`, content: '' })) };
    });
    // As moried renames a task: where it stands, alone, since its subtasks are in the directory
    // its UUID names.
    apiMocks.renameNote.mockImplementation(async (path: string, name: string) => {
        const to = `${path.slice(0, path.lastIndexOf('/') + 1)}${name}`;
        const moved = files.get(path);
        if (moved === undefined) {
            throw { isAxiosError: true, response: { status: 404 } };
        }
        if (to === path) {
            return [];
        }
        commit += 1;
        files.delete(path);
        files.set(to, { ...moved, path: to });
        return [[path, to]];
    });
    // As moried lays a move out: the task's file into its new parent's directory, the one named
    // by the parent's UUID, and the files in its own directory with it, all in one commit.
    apiMocks.moveTask.mockImplementation(async (path: string, parent: string | null) => {
        const directoryOf = (file: string) => `${file.slice(0, file.lastIndexOf('/'))}/${file.replace(/\.md$/, '').slice(-36)}`;
        const name = path.slice(path.lastIndexOf('/') + 1);
        const to = parent === null ? `.tasks/${name}` : `${directoryOf(parent)}/${name}`;
        const renames: [string, string][] = [[path, to]];
        for (const file of files.keys()) {
            if (file.startsWith(`${directoryOf(path)}/`)) {
                renames.push([file, directoryOf(to) + file.slice(directoryOf(path).length)]);
            }
        }
        commit += 1;
        for (const [from, moved] of renames) {
            const entry = files.get(from);
            if (entry !== undefined) {
                files.delete(from);
                files.set(moved, { ...entry, path: moved });
            }
        }
        return renames;
    });
    apiMocks.deleteNote.mockImplementation(async (path: string) => {
        commit += 1;
        files.delete(path);
        return { data: true };
    });
    // As moried deletes a task: not while anything is in the directory named by its UUID.
    apiMocks.deleteTask.mockImplementation(async (path: string) => {
        if (!files.has(path)) {
            throw { isAxiosError: true, response: { status: 404 } };
        }
        const directory = `${path.slice(0, path.lastIndexOf('/'))}/${path.replace(/\.md$/, '').slice(-36)}/`;
        if ([...files.keys()].some((file) => file.startsWith(directory))) {
            throw { isAxiosError: true, response: { status: 409, data: 'It has subtasks. Delete them, or move them elsewhere, first.' } };
        }
        commit += 1;
        files.delete(path);
    });

    return {
        paths: () => [...files.keys()].sort(),
        lag: (listings: number) => {
            lagging = listings;
        },
    };
}

async function load() {
    vi.resetModules();
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', FakeIDBKeyRange);
    setActivePinia(createPinia());
    return await import('@/stores/tasks');
}

async function storeWith(specs: Spec[]) {
    const mod = await load();
    const repo = repository(specs);
    const store = mod.useTasksStore();
    await store.init();
    return { store, repo, ...mod };
}

const titles = (items: TaskTreeItem[]): unknown[] =>
    items.map((i) => (i.children === undefined ? i.title : { [i.title as string]: titles(i.children) }));

beforeEach(() => {
    vi.clearAllMocks();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

//   1 Parent   #work
//   +- 2 Child #work
//   3 Alpha    #work
//   4 Beta     #home
//   5 Gamma    #work
//   6 Delta
const sample: Spec[] = [
    { path: `.tasks/${uuid(1)}.md`, title: 'Parent', tags: ['work'], day: 1 },
    { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, title: 'Child', tags: ['work'], day: 2 },
    { path: `.tasks/${uuid(3)}.md`, title: 'Alpha', tags: ['work'], day: 3 },
    { path: `.tasks/${uuid(4)}.md`, title: 'Beta', tags: ['home'], day: 4 },
    { path: `.tasks/${uuid(5)}.md`, title: 'Gamma', tags: ['work'], day: 5 },
    { path: `.tasks/${uuid(6)}.md`, title: 'Delta', day: 6 },
];

describe('the derived forest', () => {
    for (const fixture of hierarchyFixtures) {
        it(`matches shared hierarchy: ${fixture.name}`, async () => {
            const mod = await load();
            apiMocks.getEntries.mockResolvedValue({
                kind: 'full',
                commit: 'hierarchy',
                head: 'hierarchy',
                entries: fixture.entries.map((item) => ({
                    ...entry({ path: item.path }),
                    metadata: item.metadata ? { tags: [], ...item.metadata } : null,
                })),
            });
            const store = mod.useTasksStore();
            await store.init();
            store.now = Date.parse('2026-10-04T00:00:00Z');
            for (const expected of fixture.expected) {
                const id = store.allTasks.find((task) => task.path === expected.path)!.uuid;
                expect(store.urgency(id).level).toBe(expected.level);
                expect(store.progress(id) ?? null).toBe(expected.progress);
            }
        });
    }
    it('is empty until loaded, and reports it', async () => {
        const mod = await load();
        repository(sample);
        const store = mod.useTasksStore();
        expect(store.isLoaded).toBe(false);
        expect(store.hasData).toBe(false);
        await store.init();
        expect(store.isLoaded).toBe(true);
        expect(store.hasData).toBe(true);
    });

    it('holds every task under .tasks/ and nothing else', async () => {
        const { store } = await storeWith([...sample, { path: 'notes/a.md', title: 'Not a task' }]);
        expect(store.allTasks.map((t) => t.title).sort())
            .toEqual(['Alpha', 'Beta', 'Child', 'Delta', 'Gamma', 'Parent']);
    });

    it('exposes the tree, newest first', async () => {
        const { store } = await storeWith(sample);
        expect(titles(store.tree)).toEqual(['Delta', 'Gamma', 'Beta', 'Alpha', { Parent: ['Child'] }]);
    });

    it('orders the tree by status, and leaves the lists beside it newest first', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, title: 'Started', status: 'in_progress', day: 1 },
            { path: `.tasks/${uuid(1)}/${uuid(3)}.md`, title: 'Waiting step', status: 'waiting', day: 1 },
            { path: `.tasks/${uuid(1)}/${uuid(4)}.md`, title: 'Newer step', status: 'todo', day: 2 },
            { path: `.tasks/${uuid(2)}.md`, title: 'Newer', status: 'todo', day: 2 },
        ]);
        expect(titles(store.tree)).toEqual([{ Started: ['Waiting step', 'Newer step'] }, 'Newer']);
        expect(store.allTasks.map((t) => t.title)).toEqual(['Newer', 'Started', 'Newer step', 'Waiting step']);
        expect(store.flattenDescendants(uuid(1)).map((t) => t.title)).toEqual(['Newer step', 'Waiting step']);
    });

    it('moves a task in the tree as its status changes', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, title: 'Older', status: 'todo', day: 1 },
            { path: `.tasks/${uuid(2)}.md`, title: 'Newer', status: 'todo', day: 2 },
        ]);
        expect(titles(store.tree)).toEqual(['Newer', 'Older']);

        await store.setStatus(`.tasks/${uuid(1)}.md`, { kind: 'in_progress' }, '"drawn"');

        expect(titles(store.tree)).toEqual(['Older', 'Newer']);
    });

    it('resolves a path to its uuid', async () => {
        const { store } = await storeWith(sample);
        expect(store.idByPath(`.tasks/${uuid(3)}.md`)).toBe(uuid(3));
        expect(store.idByPath('.tasks/nope.md')).toBeUndefined();
    });

    it('flattens descendants of a node', async () => {
        const { store } = await storeWith(sample);
        expect(store.flattenDescendants(uuid(1)).map((t) => t.title)).toEqual(['Child']);
        expect(store.flattenDescendants(uuid(3))).toEqual([]);
    });
});

describe('known tags and contacts', () => {
    it('counts each tag across every task, most used first', async () => {
        const { store } = await storeWith(sample);
        expect(store.knownTags).toEqual([['work', 4], ['home', 1]]);
    });

    // Each of these the schema check reports, and the counting must not throw on any of them.
    it('counts only the text items of a list of tags', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, tags: 5 as never },
            { path: `.tasks/${uuid(2)}.md`, tags: { work: 1 } as never },
            { path: `.tasks/${uuid(3)}.md`, tags: 'work' as never },
            { path: `.tasks/${uuid(4)}.md`, tags: [2024, 'home', null] as never },
        ]);
        expect(store.knownTags).toEqual([['home', 1]]);
    });

    it('counts only the contacts of tasks still waiting, and none left blank', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, status: 'waiting', contact: 'Alice' },
            { path: `.tasks/${uuid(2)}.md`, status: 'waiting', contact: 'Bob' },
            { path: `.tasks/${uuid(3)}.md`, status: 'waiting', contact: 'Bob' },
            { path: `.tasks/${uuid(4)}.md`, status: 'waiting', contact: ' ' },
            { path: `.tasks/${uuid(5)}.md`, status: 'done', contact: 'Carol' },
        ]);
        expect(store.knownContacts).toEqual([['Bob', 2], ['Alice', 1]]);
    });
});

describe('accessors', () => {
    it('reports the parent a task has, and none at the top', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentOf(uuid(2))).toBe(uuid(1));
        expect(store.parentOf(uuid(1))).toBeNull();
        expect(store.parentOf(uuid(3))).toBeNull();
        expect(store.parentOf('unknown')).toBeNull();
    });

    it('resolves a uuid to its task and the tasks under it', async () => {
        const { store } = await storeWith(sample);
        expect(store.node(uuid(1))?.title).toBe('Parent');
        expect(store.node('unknown')).toBeUndefined();
        expect(store.childrenOf(uuid(1)).map((t) => t.title)).toEqual(['Child']);
    });
});

describe('ancestorsOf', () => {
    it('lists the tasks above one, root first', async () => {
        const { store } = await storeWith([
            ...sample,
            { path: `.tasks/${uuid(1)}/${uuid(2)}/${uuid(7)}.md`, title: 'Grandchild' },
        ]);
        expect(store.ancestorsOf(uuid(7)).map((t) => t.title)).toEqual(['Parent', 'Child']);
        expect(store.ancestorsOf(uuid(2)).map((t) => t.title)).toEqual(['Parent']);
        expect(store.ancestorsOf(uuid(1))).toEqual([]);
    });

    it('lists only the ones under a given ancestor', async () => {
        const { store } = await storeWith([
            ...sample,
            { path: `.tasks/${uuid(1)}/${uuid(2)}/${uuid(7)}.md`, title: 'Grandchild' },
        ]);
        expect(store.ancestorsOf(uuid(7), uuid(1)).map((t) => t.title)).toEqual(['Child']);
        expect(store.ancestorsOf(uuid(7), uuid(2))).toEqual([]);
    });

    it('lists them all below a task it is not under', async () => {
        const { store } = await storeWith([
            ...sample,
            { path: `.tasks/${uuid(1)}/${uuid(2)}/${uuid(7)}.md`, title: 'Grandchild' },
        ]);
        expect(store.ancestorsOf(uuid(7), uuid(3)).map((t) => t.title)).toEqual(['Parent', 'Child']);
        expect(store.ancestorsOf(uuid(7), uuid(7)).map((t) => t.title)).toEqual(['Parent', 'Child']);
    });

    it('lists none for a task at the top, or one not listed', async () => {
        const { store } = await storeWith(sample);
        expect(store.ancestorsOf(uuid(3))).toEqual([]);
        expect(store.ancestorsOf('unknown')).toEqual([]);
    });
});

describe('rowTitles', () => {
    it('names a task by its title and those above it under the list\'s root', async () => {
        const { store } = await storeWith([
            ...sample,
            { path: `.tasks/${uuid(1)}/${uuid(2)}/${uuid(7)}.md`, title: 'Grandchild' },
        ]);
        const task = store.node(uuid(7))!;
        expect(store.rowTitles(task)).toEqual({ own: 'Grandchild', ancestors: ['Parent', 'Child'] });
        expect(store.rowTitles(task, uuid(1))).toEqual({ own: 'Grandchild', ancestors: ['Child'] });
        expect(store.rowTitles(store.node(uuid(3))!)).toEqual({ own: 'Alpha', ancestors: [] });
    });

    it('names a task without a title Untitled, above a row or on it', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, title: '' },
            { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, title: '' },
        ]);
        expect(store.rowTitles(store.node(uuid(2))!)).toEqual({ own: 'Untitled', ancestors: ['Untitled'] });
    });
});

describe('parentAt', () => {
    it('finds the task a path sits under, listed or not', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentAt(`.tasks/${uuid(1)}/${uuid(2)}.md`)?.uuid).toBe(uuid(1));
        expect(store.parentAt(`.tasks/${uuid(1)}/${uuid(2)}/${uuid(9)}.md`)?.uuid).toBe(uuid(2));
    });

    it('finds none at the top, or where no file covers the directory', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentAt(`.tasks/${uuid(9)}.md`)).toBeUndefined();
        expect(store.parentAt(`.tasks/${uuid(7)}/${uuid(9)}.md`)).toBeUndefined();
    });

    // As the backend parents a task: by the UUID its directory is named after.
    it('finds a task named with a readable prefix over the directory named by its UUID', async () => {
        const { store } = await storeWith([...sample, { path: `.tasks/named-${uuid(7)}.md`, title: 'Named' }]);
        expect(store.parentAt(`.tasks/${uuid(7)}/${uuid(9)}.md`)?.uuid).toBe(uuid(7));
        expect(store.parentAt(`.tasks/named-${uuid(7)}/${uuid(9)}.md`)).toBeUndefined();
    });

    it('agrees with the forest about every listed task', async () => {
        const { store } = await storeWith(sample);
        for (const task of store.allTasks) {
            expect(store.parentAt(task.path)?.uuid ?? null).toBe(task.parent);
        }
    });
});

describe('pathUnder', () => {
    it('places a task below a directory per ancestor of its parent, root first', async () => {
        const { store } = await storeWith(sample);
        expect(store.pathUnder(uuid(2), uuid(9))).toBe(`.tasks/${uuid(1)}/${uuid(2)}/${uuid(9)}.md`);
        expect(store.pathUnder(uuid(3), uuid(9))).toBe(`.tasks/${uuid(3)}/${uuid(9)}.md`);
    });

    it('places a task without a parent at the top', async () => {
        const { store } = await storeWith(sample);
        expect(store.pathUnder(null, uuid(9))).toBe(`.tasks/${uuid(9)}.md`);
    });

    // 2's own parent file is gone, so the forest re-roots it, yet its children still belong in the
    // directory its file covers.
    it('places a task where the forest finds it under a parent re-rooted by a missing file', async () => {
        const { store } = await storeWith([{ path: `.tasks/${uuid(1)}/${uuid(2)}.md`, title: 'Orphan' }]);
        expect(store.parentOf(uuid(2))).not.toBe(uuid(1));
        expect(store.pathUnder(uuid(2), uuid(9))).toBe(`.tasks/${uuid(1)}/${uuid(2)}/${uuid(9)}.md`);
    });

    // A directory must be a bare UUIDv4, and `named-<uuid>.md` covers the one named by its UUID.
    it('places a task under a parent named with a readable prefix where the forest finds it', async () => {
        const { store } = await storeWith([{ path: `.tasks/named-${uuid(2)}.md`, title: 'Named' }]);
        expect(store.pathUnder(uuid(2), uuid(9))).toBe(`.tasks/${uuid(2)}/${uuid(9)}.md`);
        expect(store.parentAt(store.pathUnder(uuid(2), uuid(9)))?.uuid).toBe(uuid(2));
    });

    it('refuses a parent the forest does not hold', async () => {
        const { store } = await storeWith(sample);
        expect(() => store.pathUnder(uuid(9), uuid(8))).toThrow();
    });
});

describe('save', () => {
    const task = (id: string): Task => ({
        uuid: id,
        title: 'Written',
        tags: [],
        status: { kind: 'todo' },
        note: '',
    });

    it('asks moried to make it and does not return before the listing shows it', async () => {
        const { store, repo } = await storeWith([]);
        const path = `.tasks/${uuid(7)}.md`;
        await store.save(task(uuid(7)), path);

        // All of it, as a new task holds nothing to keep.
        expect(apiMocks.createTasks).toHaveBeenCalledWith([{ path, task: { title: 'Written', status: { kind: 'todo' } } }]);
        expect(apiMocks.saveFileChecked).not.toHaveBeenCalled();
        expect(repo.paths()).toEqual([path]);
        // The forest is derived, so the task is present without any local bookkeeping.
        expect(store.allTasks.map((t) => t.uuid)).toEqual([uuid(7)]);
    });

    // A read that fails leaves the editor with no task, offering to create one where the note it
    // could not read is: moried makes a task only where there is no file.
    it('creates a task only where there is no note', async () => {
        const { store } = await storeWith(sample);

        await expect(store.save(task(uuid(3)), `.tasks/${uuid(3)}.md`)).rejects.toThrow('already exists');
        expect(apiMocks.addNote).not.toHaveBeenCalled();
    });
});

describe('save over a note', () => {
    const read = (id: string): Task => ({
        uuid: id,
        title: 'Written',
        tags: [],
        status: { kind: 'todo' },
        note: '',
        source: '---\ntask:\n    status:\n        kind: todo\n---\n\n# Alpha\n',
        etag: '"as-read"',
    });
    // As axios rejects the 412 moried answers when the note is no longer the blob named.
    const preconditionFailed = () => Object.assign(new Error('Request failed with status code 412'), {
        isAxiosError: true,
        response: { status: 412 },
    });
    const written = (version: string) => ({ commit: 'c', task: { path: `.tasks/${uuid(3)}.md`, version, content: `---\ntask:\n    status:\n        kind: todo\n---\n\n# Written ${version}\n` } });

    it('asks only for what the editor changed, of the note it was read from', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.changeTask.mockResolvedValueOnce(written('"as-written"'));

        // The note it left, as moried wrote it, for the editor's next save to count from.
        await expect(store.save(read(uuid(3)), path)).resolves.toEqual(written('"as-written"').task);

        // The note reads as "Alpha", a to-do without tags: only the title differs.
        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, '"as-read"', { title: 'Written' });
        expect(apiMocks.saveFileChecked).not.toHaveBeenCalled();
        expect(apiMocks.addNote).not.toHaveBeenCalled();
    });

    it('asks for nothing of a task saved as it was read, and still gives its version', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.changeTask.mockResolvedValueOnce({ commit: null, task: { path, version: '"as-read"', content: '' } });

        await expect(store.save({ ...read(uuid(3)), title: 'Alpha' }, path)).resolves.toMatchObject({ version: '"as-read"' });

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, '"as-read"', {});
    });

    it('takes a note read without an ETag for one that changed', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;

        await store.save({ ...read(uuid(3)), etag: undefined }, path);

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, 'absent', expect.any(Object));
    });

    // moried refuses it whatever happened since, short of the note already saying all of it, so
    // the reader is told that rather than of a change elsewhere that need not have been.
    it('says why a save of a note read without an ETag was refused', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce(preconditionFailed());

        const error = await store.save({ ...read(uuid(3)), etag: undefined }, `.tasks/${uuid(3)}.md`).catch((refusal: Error) => refusal);

        expect(String(error)).toContain('opened without the version it was read at');
        expect(String(error)).not.toContain('changed elsewhere');
    });

    // The editor stays open after a save, so the note may move on while it is: completed through
    // MCP, its dates set on another device. Changing it as the form reads would undo that
    // unannounced.
    it('refuses to change a note changed since the task was read', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce(preconditionFailed());

        await expect(store.save(read(uuid(3)), `.tasks/${uuid(3)}.md`)).rejects.toThrow('changed elsewhere');
    });

    // The editor saves to the path it read the task from, which a move, a rename or a deletion
    // elsewhere empties.
    it('says a task gone from where it was read was not saved', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 404 } });

        await expect(store.save(read(uuid(3)), `.tasks/${uuid(3)}.md`)).rejects.toThrow('moved, renamed or deleted elsewhere since it was opened, so it was not saved');
    });

    it('says why moried refused a change', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 409, data: 'estimate must be hours and minutes, such as 3h, 90m or 1h 30m.' } });

        await expect(store.save(read(uuid(3)), `.tasks/${uuid(3)}.md`)).rejects.toThrow('estimate must be hours and minutes');
    });

    // Only the listing failed to follow. Taken for a failed save, it left the editor to check its
    // next one against the version before this, which found this one there and refused.
    it('keeps the version it wrote when the listing cannot be refreshed', async () => {
        const { store, SavedUnlisted } = await storeWith(sample);
        apiMocks.changeTask.mockResolvedValueOnce(written('"as-written"'));
        apiMocks.getEntries.mockRejectedValue(new Error('offline'));

        const saving = store.save(read(uuid(3)), `.tasks/${uuid(3)}.md`);

        await expect(saving).rejects.toBeInstanceOf(SavedUnlisted);
        await expect(saving).rejects.toMatchObject({ written: written('"as-written"').task });
    });
});

describe('createAll', () => {
    const make = (path: string) => ({ path, task: { title: path, status: { kind: 'todo' } } as TaskChange });

    it('asks for every task at once and does not return before the listing nests them', async () => {
        const { store, repo } = await storeWith([]);
        const parent = `.tasks/${uuid(1)}.md`;
        const child = `.tasks/${uuid(1)}/${uuid(2)}.md`;
        repo.lag(2);

        await store.createAll([make(parent), make(child)]);

        expect(apiMocks.createTasks).toHaveBeenCalledTimes(1);
        expect(apiMocks.createTasks.mock.calls[0][0].map(({ path }) => path)).toEqual([parent, child]);
        expect(store.childrenOf(uuid(1)).map((t) => t.uuid)).toEqual([uuid(2)]);
    });

    // moried makes them in one commit or makes none, so there is nothing half made to carry on from.
    it('makes none of them when moried refuses one, and says why', async () => {
        const { store, repo } = await storeWith(sample);

        await expect(store.createAll([
            make(`.tasks/${uuid(7)}.md`),
            make(`.tasks/${uuid(3)}.md`),
        ])).rejects.toThrow('already exists');

        expect(repo.paths()).not.toContain(`.tasks/${uuid(7)}.md`);
    });

    it('asks for nothing when there is nothing to make', async () => {
        const { store } = await storeWith([]);
        await store.createAll([]);
        expect(apiMocks.createTasks).not.toHaveBeenCalled();
    });

    // Only the listing failed to follow. Taken for a failure to make them, the quick add offered
    // the outline again, and adding it made every task a second time.
    it('says they were made when the listing cannot be refreshed', async () => {
        const { store, SavedUnlisted } = await storeWith([]);
        apiMocks.getEntries.mockRejectedValue(new Error('offline'));

        await expect(store.createAll([make(`.tasks/${uuid(1)}.md`)])).rejects.toBeInstanceOf(SavedUnlisted);
        expect(apiMocks.createTasks).toHaveBeenCalledTimes(1);
    });
});

describe('setStatus', () => {
    it('asks moried for the status alone, of the version the view drew, and waits for the listing', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        const syncs = apiMocks.getEntries.mock.calls.length;

        await store.setStatus(path, { kind: 'blocked', blocked_by: 'the vendor' }, '"drawn"');

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, '"drawn"', { status: { kind: 'blocked', blocked_by: 'the vendor' } });
        expect(apiMocks.addNote).not.toHaveBeenCalled();
        expect(apiMocks.getEntries.mock.calls.length).toBeGreaterThan(syncs);
    });

    // The case settling on the path alone missed: the note is listed before the write as after it.
    // Two stale listings, because a refresh already asks twice when the first one lags; settling
    // is what waits beyond that.
    it('does not return while the listing still has the old status', async () => {
        const { store, repo } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        repo.lag(2);

        await store.setStatus(path, { kind: 'in_progress' }, '"drawn"');

        expect(store.node(uuid(3))?.metadata?.task?.status?.kind).toBe('in_progress');
    });

    it('still syncs when the note already had the status', async () => {
        const { store } = await storeWith([{ path: `.tasks/${uuid(3)}.md`, title: 'Alpha', status: 'blocked' }]);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.changeTask.mockResolvedValueOnce({ commit: null, task: { path, version: '"v"', content: '' } });
        const syncs = apiMocks.getEntries.mock.calls.length;

        await store.setStatus(path, { kind: 'blocked', blocked_by: 'the vendor' }, '"drawn"');

        expect(apiMocks.getEntries.mock.calls.length).toBeGreaterThan(syncs);
    });

    // moried requires a version, and the view names the one it drew: a task drawn from a listing
    // too old to carry one is named so that moried refuses the change as one of a task changed
    // since, rather than making it unchecked. Refused whether or not anything changed, short of
    // the note already saying it, which the reader is told as it is, and the listing is taken again
    // to carry one.
    it('names a version for a task drawn without one, which moried refuses', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 412 } });
        const syncs = apiMocks.getEntries.mock.calls.length;

        const error = await store.setStatus(path, { kind: 'in_progress' }, undefined).catch((refusal: Error) => refusal);

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, 'absent', { status: { kind: 'in_progress' } });
        expect(String(error)).toContain('Its status was left as it is: this was drawn from a listing too old to say which version');
        expect(String(error)).not.toContain('changed elsewhere');
        expect(apiMocks.getEntries.mock.calls.length).toBeGreaterThan(syncs);
    });

    it('says why moried refused', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 409, data: '`blocked` needs blocked_by: what is blocking it.' } });
        await expect(store.setStatus(`.tasks/${uuid(3)}.md`, { kind: 'blocked', blocked_by: '' }, '"drawn"')).rejects.toThrow('needs blocked_by');
    });

    // The view names the path it drew the task at, which a move, a rename or a deletion elsewhere
    // empties: moried finds no note there. Said so, rather than as a bare 404, and the listing is
    // taken again, for the view to draw the task where it is now.
    it('says the task left the path it was drawn at, and takes the listing again', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 404 } });
        const syncs = apiMocks.getEntries.mock.calls.length;

        await expect(store.setStatus(`.tasks/${uuid(3)}.md`, { kind: 'in_progress' }, '"drawn"'))
            .rejects.toThrow('moved, renamed or deleted elsewhere since this was drawn');

        expect(apiMocks.getEntries.mock.calls.length).toBeGreaterThan(syncs);
    });
});

// Only the listing failed to follow. Taken for a failed change, it told the reader of the board that
// the task was not moved, or of the plan that it was not completed.
describe('a listing that cannot be refreshed after a change', () => {
    type TasksStore = Awaited<ReturnType<typeof storeWith>>['store'];
    const path = `.tasks/${uuid(3)}.md`;

    it.each([
        ['status', (store: TasksStore) => store.setStatus(path, { kind: 'in_progress' }, '"drawn"')],
        ['estimate', (store: TasksStore) => store.setEstimate(path, '2h', '"drawn"')],
    ])('leaves the change of the %s said to be made', async (_what, change) => {
        const { store, SavedUnlisted } = await storeWith(sample);
        apiMocks.getEntries.mockRejectedValue(new Error('offline'));

        const changing = change(store);

        await expect(changing).rejects.toBeInstanceOf(SavedUnlisted);
        await expect(changing).rejects.toThrow('the task list could not be refreshed: offline');
        expect(apiMocks.changeTask).toHaveBeenCalledTimes(1);
    });

    // Made in the listing here as moried answers, so there is nothing it does not show.
    it('leaves a deletion like any other', async () => {
        const { store } = await storeWith(sample);
        apiMocks.getEntries.mockRejectedValue(new Error('offline'));

        await expect(store.remove(path)).resolves.toBe(true);

        expect(store.node(uuid(3))).toBeUndefined();
    });

    it('leaves a move like any other', async () => {
        const { store } = await storeWith(sample);
        apiMocks.getEntries.mockRejectedValue(new Error('offline'));

        await store.move(uuid(3), uuid(4));

        expect(store.parentOf(uuid(3))).toBe(uuid(4));
    });
});

describe('setEstimate', () => {
    it('asks moried for the estimate alone, of the version the view drew, and waits for the listing', async () => {
        const { store, repo } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        repo.lag(2);

        await store.setEstimate(path, '1h 30m', '"drawn"');

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, '"drawn"', { estimate: '1h 30m' });
        expect(apiMocks.saveFileChecked).not.toHaveBeenCalled();
        expect(store.node(uuid(3))?.metadata?.task?.estimate).toBe('1h 30m');
    });

    it('says why moried refused', async () => {
        const { store } = await storeWith(sample);
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 409, data: 'estimate must be hours and minutes, such as 3h, 90m or 1h 30m.' } });
        await expect(store.setEstimate(`.tasks/${uuid(3)}.md`, 'soon', '"drawn"')).rejects.toThrow('estimate must be');
    });

    it('names a version for a task drawn without one, and says why moried refused it', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.changeTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 412 } });

        await expect(store.setEstimate(path, '2h', undefined)).rejects.toThrow('Its estimate was left as it is: this was drawn from a listing too old');

        expect(apiMocks.changeTask).toHaveBeenCalledWith(path, 'absent', { estimate: '2h' });
    });
});

describe('remove', () => {
    it('deletes the file and drops the task from the forest', async () => {
        const { store, repo } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        await expect(store.remove(path)).resolves.toBe(true);
        expect(repo.paths()).not.toContain(path);
        expect(store.allTasks.map((t) => t.title)).not.toContain('Alpha');
    });

    it('says why moried refused, without touching the forest', async () => {
        const { store } = await storeWith(sample);
        apiMocks.deleteTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 409, data: 'It has files under it.' } });
        await expect(store.remove(`.tasks/${uuid(3)}.md`)).rejects.toThrow('It has files under it.');
        expect(store.allTasks.map((t) => t.title)).toContain('Alpha');
    });

    it('leaves a failure that is no refusal as it is', async () => {
        const { store } = await storeWith(sample);
        const failure = { isAxiosError: true, response: { status: 401 } };
        apiMocks.deleteTask.mockRejectedValueOnce(failure);
        await expect(store.remove(`.tasks/${uuid(3)}.md`)).rejects.toBe(failure);
    });

    // The editor deletes the task it shows, and a task saved since is another.
    it('deletes only the version named, and says so where the task has changed', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.deleteTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 412 } });
        await expect(store.remove(path, '"v1"')).rejects.toThrow('The task changed elsewhere since it was opened.');
        expect(apiMocks.deleteTask).toHaveBeenLastCalledWith(path, '"v1"');
        expect(store.allTasks.map((t) => t.title)).toContain('Alpha');
    });

    // The editor names `absent` for a task it read without an ETag, a version no note has, which
    // moried refuses whatever happened since: the reader is told that rather than of a change
    // elsewhere that need not have been, as for a save of it.
    it('says why a deletion of a task read without an ETag was refused', async () => {
        const { store } = await storeWith(sample);
        const path = `.tasks/${uuid(3)}.md`;
        apiMocks.deleteTask.mockRejectedValueOnce({ isAxiosError: true, response: { status: 412 } });

        const error = await store.remove(path, 'absent').catch((refusal: Error) => refusal);

        expect(String(error)).toContain('opened without the version it was read at');
        expect(String(error)).not.toContain('changed elsewhere');
        expect(store.allTasks.map((t) => t.title)).toContain('Alpha');
    });

    // Its subtasks live in the directory it names, which deleting its file leaves behind: they
    // would be shown at the top of the tree, with nothing to say what they were part of. moried
    // is what refuses, for the web app as for `delete_task`.
    it('deletes no task moried says has subtasks', async () => {
        const { store, repo } = await storeWith(sample);
        await expect(store.remove(`.tasks/${uuid(1)}.md`)).rejects.toThrow('It has subtasks.');
        expect(apiMocks.deleteNote).not.toHaveBeenCalled();
        expect(repo.paths()).toContain(`.tasks/${uuid(1)}.md`);
        expect(store.childrenOf(uuid(1)).map((t) => t.title)).toEqual(['Child']);
    });

    // A view left open syncs only as it mounts, so a subtask added since -- through MCP, on another
    // device -- is not in the listing it holds.
    it('refuses a task given a subtask since the listing was read', async () => {
        const { store, repo } = await storeWith(sample);
        const parent = `.tasks/${uuid(3)}.md`;
        await apiMocks.addNote(`.tasks/${uuid(3)}/${uuid(9)}.md`, '---\ntask:\n    status:\n        kind: todo\n---\n');
        expect(store.childrenOf(uuid(3))).toEqual([]);

        await expect(store.remove(parent)).rejects.toThrow('subtasks');
        expect(repo.paths()).toContain(parent);
    });

    // A delete asked for while a move is under way waits for it, and is of the tree as the move
    // leaves it.
    it('refuses a task whose subtasks are still being moved with it', async () => {
        const { store } = await storeWith(sample);
        const moved = `.tasks/${uuid(3)}/${uuid(1)}.md`;
        const moveTask = apiMocks.moveTask.getMockImplementation()!;
        let release!: () => void;
        const held = new Promise<void>((resolve) => {
            release = resolve;
        });
        apiMocks.moveTask.mockImplementationOnce(async (path, parent) => {
            await held;
            return moveTask(path, parent);
        });

        const moving = store.move(uuid(1), uuid(3));
        const refused = expect(store.remove(moved)).rejects.toThrow('subtasks');
        release();
        await moving;

        await refused;
        // Asked of the path the move left the task at, not of one it had not reached yet.
        expect(apiMocks.deleteTask.mock.calls).toEqual([[moved, undefined]]);
    });
});

describe('parentForDrop', () => {
    it('moves a task under the task it is dropped on', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentForDrop(uuid(2), uuid(3))).toBe(uuid(3));
        expect(store.parentForDrop(uuid(3), uuid(1))).toBe(uuid(1));
    });

    it('refuses the task itself, a task under it, and the parent it has', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentForDrop(uuid(1), uuid(1))).toBeUndefined();
        expect(store.parentForDrop(uuid(1), uuid(2))).toBeUndefined();
        expect(store.parentForDrop(uuid(2), uuid(1))).toBeUndefined();
    });

    it('takes a task named with a readable prefix', async () => {
        const { store } = await storeWith([
            ...sample,
            { path: `.tasks/plan-${uuid(8)}.md`, title: 'Prefixed', day: 8 },
        ]);
        expect(store.parentForDrop(uuid(3), uuid(8))).toBe(uuid(8));
    });

    it('takes a parent re-rooted by a missing file, where the forest still finds its children', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, title: 'Orphan' },
            { path: `.tasks/${uuid(3)}.md`, title: 'Moved' },
        ]);
        expect(store.parentForDrop(uuid(3), uuid(2))).toBe(uuid(2));
    });

    it('refuses a task it does not hold, dragged or dropped on', async () => {
        const { store } = await storeWith(sample);
        expect(store.parentForDrop('unknown', uuid(1))).toBeUndefined();
        expect(store.parentForDrop(uuid(3), 'unknown')).toBeUndefined();
    });
});

describe('move', () => {
    it('moves a task under a parent re-rooted by a missing file, where the forest finds it', async () => {
        const { store, repo } = await storeWith([
            { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, title: 'Orphan' },
            { path: `.tasks/${uuid(3)}.md`, title: 'Moved' },
        ]);
        await store.move(uuid(3), uuid(2));

        expect(repo.paths()).toContain(`.tasks/${uuid(1)}/${uuid(2)}/${uuid(3)}.md`);
        expect(store.parentOf(uuid(3))).toBe(uuid(2));
    });

    it('moves the task and every descendant, preserving the nesting', async () => {
        const { store, repo } = await storeWith(sample);
        await store.move(uuid(1), uuid(4));

        expect(repo.paths()).toContain(`.tasks/${uuid(4)}/${uuid(1)}.md`);
        expect(repo.paths()).toContain(`.tasks/${uuid(4)}/${uuid(1)}/${uuid(2)}.md`);
        expect(store.parentOf(uuid(1))).toBe(uuid(4));
        expect(store.parentOf(uuid(2))).toBe(uuid(1));
    });

    // A readable name is the author's, and the tasks under it are in the directory named by its UUID.
    it('moves a task named with a readable prefix with its name, and the tasks under it', async () => {
        const { store, repo } = await storeWith([
            ...sample,
            { path: `.tasks/plan-${uuid(8)}.md`, title: 'Prefixed', day: 8 },
            { path: `.tasks/${uuid(8)}/${uuid(9)}.md`, title: 'Step', day: 9 },
        ]);
        expect(store.parentOf(uuid(9))).toBe(uuid(8));
        await store.move(uuid(8), uuid(4));

        expect(apiMocks.moveTask.mock.calls).toEqual([
            [`.tasks/plan-${uuid(8)}.md`, `.tasks/${uuid(4)}.md`],
        ]);
        expect(repo.paths()).toContain(`.tasks/${uuid(4)}/${uuid(8)}/${uuid(9)}.md`);
        expect(repo.paths()).toContain(`.tasks/${uuid(4)}/plan-${uuid(8)}.md`);
        expect(store.parentOf(uuid(8))).toBe(uuid(4));
        expect(store.parentOf(uuid(9))).toBe(uuid(8));
    });

    it('moves a task back out to the top', async () => {
        const { store, repo } = await storeWith(sample);
        await store.move(uuid(2), null);
        expect(repo.paths()).toContain(`.tasks/${uuid(2)}.md`);
        expect(store.node(uuid(2))?.parent).toBeNull();
    });

    // By the task and its new parent, for moried to lay out and make whole: not a rename a file.
    it('asks for the whole move at once, and renames nothing itself', async () => {
        const { store } = await storeWith(sample);
        await store.move(uuid(1), uuid(4));
        expect(apiMocks.moveTask.mock.calls).toEqual([[`.tasks/${uuid(1)}.md`, `.tasks/${uuid(4)}.md`]]);
        expect(apiMocks.renameNote).not.toHaveBeenCalled();
    });

    it('moves a task from where the move before it put it, asked for while that one ran', async () => {
        const { store, repo } = await storeWith(sample);
        await Promise.all([store.move(uuid(1), uuid(4)), store.move(uuid(2), uuid(6))]);

        expect(apiMocks.moveTask.mock.calls).toEqual([
            [`.tasks/${uuid(1)}.md`, `.tasks/${uuid(4)}.md`],
            [`.tasks/${uuid(4)}/${uuid(1)}/${uuid(2)}.md`, `.tasks/${uuid(6)}.md`],
        ]);
        expect(repo.paths()).toContain(`.tasks/${uuid(6)}/${uuid(2)}.md`);
    });

    it('starts a move once the one before it is done, without waiting for a sync', async () => {
        const { store } = await storeWith(sample);
        // The listing held back, as a slow sync holds it.
        let release!: () => void;
        const held = new Promise<void>((resolve) => { release = resolve; });
        const listing = apiMocks.getEntries.getMockImplementation()!;
        apiMocks.getEntries.mockImplementation(async (since) => {
            await held;
            return await listing(since);
        });

        const first = store.move(uuid(3), uuid(4));
        const second = store.move(uuid(5), uuid(4));
        await vi.waitFor(() => expect(apiMocks.moveTask).toHaveBeenCalledTimes(2));
        release();
        await Promise.all([first, second]);
        expect(store.parentOf(uuid(5))).toBe(uuid(4));
    });

    it('still runs a move asked for after one that failed', async () => {
        const { store } = await storeWith(sample);
        const refused = store.move(uuid(1), uuid(2));
        const moved = store.move(uuid(3), uuid(4));

        await expect(refused).rejects.toThrow(/descendant/);
        await moved;
        expect(store.parentOf(uuid(3))).toBe(uuid(4));
    });

    it('does nothing when the parent is already the one asked for', async () => {
        const { store } = await storeWith(sample);
        await store.move(uuid(2), uuid(1));
        expect(apiMocks.moveTask).not.toHaveBeenCalled();
    });

    it('refuses to move a task under its own descendant', async () => {
        const { store } = await storeWith(sample);
        await expect(store.move(uuid(1), uuid(2))).rejects.toThrow(/descendant/);
        expect(apiMocks.moveTask).not.toHaveBeenCalled();
    });

    it('refuses to move a task it does not hold', async () => {
        const { store } = await storeWith(sample);
        await expect(store.move('unknown', null)).rejects.toThrow(/unknown/);
    });
});

describe('derived parent progress', () => {
    it('combines an edited parent with its open descendants while keeping its own availability', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md` },
            { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, deadline: '1970-01-01' },
        ]);
        const { urgencyOf } = await import('@/urgency');
        const edited = urgencyOf({ deadline: '2099-01-01', available_from: '2098-01-01' }, [], {}, Date.now(), 'Asia/Tokyo');
        const inherited = store.urgency(uuid(1), edited, 'todo');
        expect(inherited.level).toBe('overdue');
        expect(inherited.actionable).toBe(false);
        expect(inherited.short_window).toBe(edited.short_window);
        expect(store.urgency(uuid(1), edited, 'done')).toEqual(edited);
    });
    it('counts done leaves, excluding canceled leaves and intermediate parents', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md` },
            { path: `.tasks/${uuid(1)}/${uuid(2)}.md`, status: 'done' },
            { path: `.tasks/${uuid(1)}/${uuid(3)}.md`, status: 'done' },
            { path: `.tasks/${uuid(1)}/${uuid(3)}/${uuid(4)}.md`, status: 'todo' },
            { path: `.tasks/${uuid(1)}/${uuid(5)}.md`, status: 'canceled' },
        ]);
        expect(store.progress(uuid(1))).toBe(50);
        expect(store.progress(uuid(2))).toBeUndefined();
        expect(store.progress(uuid(3))).toBe(0);
    });
});

describe('own urgency', () => {
    // Worked out for every task at once and kept, so it must still follow each thing it depends on.
    it('follows the clock and the settings', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, deadline: '2026-10-20' },
        ]);
        const { useTaskSettingsStore } = await import('@/stores/taskSettings');
        const settings = useTaskSettingsStore();
        store.now = Date.parse('2026-10-10T00:00:00Z');
        // About ten days left, against the default week of lead time.
        expect(store.ownUrgency(uuid(1)).level).toBe('notice');

        settings.settings = { default_lead_time: '3 days' };
        expect(store.ownUrgency(uuid(1)).level).toBe('calm');

        store.now = Date.parse('2026-10-25T00:00:00Z');
        expect(store.ownUrgency(uuid(1)).level).toBe('overdue');
    });

    // A bare date ends in moried's zone, wherever the reader is.
    it('follows the zone moried reads a bare date in', async () => {
        const { store } = await storeWith([
            { path: `.tasks/${uuid(1)}.md`, deadline: '2026-10-20' },
        ]);
        const { useZoneStore } = await import('@/stores/zone');
        const zones = useZoneStore();
        store.now = Date.parse('2026-10-20T12:00:00Z');

        // The 20th has ended at UTC+14.
        apiMocks.getZone.mockResolvedValue('Pacific/Kiritimati');
        await zones.load();
        expect(store.ownUrgency(uuid(1)).level).toBe('overdue');

        // And still has hours to go at UTC-10.
        apiMocks.getZone.mockResolvedValue('Pacific/Honolulu');
        await zones.load();
        expect(store.ownUrgency(uuid(1)).level).not.toBe('overdue');
    });

    it('gives a task no longer listed no urgency', async () => {
        const { store } = await storeWith(sample);
        expect(store.ownUrgency(uuid(99))).toMatchObject({ level: 'none', actionable: true });
    });
});
