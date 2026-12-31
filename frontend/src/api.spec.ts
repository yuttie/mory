import { beforeEach, describe, expect, it, vi } from 'vitest';

const client = vi.hoisted(() => ({
    get: vi.fn(),
    put: vi.fn(),
    post: vi.fn(),
    head: vi.fn(),
    delete: vi.fn(),
}));

vi.mock('@/axios', () => ({ getAxios: () => client }));

import { addNote, changePlans, createTasks, deleteNote, deleteTask, getFile, getNote, getTable, getTaskData, moveNote, moveTask, noteExists, refusalOf, renameNote, saveFileChecked, saveNoteChecked } from '@/api';
import { getTask } from '@/api/task';

// A path with the characters that end a URL's path early when they are not encoded.
const ODD_PATH = 'notes/name#draft?100%.md';
const ENCODED_ODD_PATH = 'notes/name%23draft%3F100%25.md';

// Which URL each call asks for is what is under test, so the answers are only what the callers
// read.
beforeEach(() => {
    vi.resetAllMocks();
    client.get.mockResolvedValue({ status: 200, data: '' });
    client.put.mockResolvedValue({ status: 200, data: null });
    client.head.mockResolvedValue({ status: 200 });
    client.delete.mockResolvedValue({ status: 200, data: true });
});

describe('the request for a table', () => {
    const file = { csv: 'a.csv', tag: '0123456789abcdef', count: 1 };
    const head = { note: 'a.md', csv: 'a.csv', title: null, version: 'v1', key: null, columns: [], views: [], actions: [], row_actions: [], problems: [], problem_count: 0 };

    it('names the rows held, and puts them back where moried leaves them out', async () => {
        const held = { ...head, rows: [['1']], files: [file] };
        client.get.mockResolvedValueOnce({ status: 200, data: { ...head, version: 'v2', files: [file, { csv: 'a.2.csv', tag: 'b', count: 1, rows: [['2']] }] }, headers: { etag: 'W/"e2"' } });
        const { table, etag } = await getTable('a#1.csv', '"e1"', held);
        expect(client.get).toHaveBeenCalledWith('/v2/tables/a%231.csv?holds=0123456789abcdef', expect.objectContaining({ headers: { 'If-None-Match': '"e1"' } }));
        expect(table).toMatchObject({ version: 'v2', rows: [['1'], ['2']] });
        expect(etag).toBe('"e2"');
    });

    // Or a moried that can give a table in part gives it as it did before.
    it('says so where nothing is held', async () => {
        client.get.mockResolvedValueOnce({ status: 304, headers: {} });
        expect(await getTable('a.csv', undefined, null)).toEqual({ table: null, etag: undefined });
        expect(client.get.mock.calls[0][0]).toBe('/v2/tables/a.csv?holds=');
    });
});

describe('the requests for a note', () => {
    it('reads a note by its encoded path', async () => {
        await getNote(ODD_PATH);
        expect(client.get.mock.calls[0][0]).toBe(`/notes/${ENCODED_ODD_PATH}`);
    });

    // Axios otherwise parses a body that happens to be JSON: a `.json` note, or a settings file in
    // the JSON that YAML also is, would reach the editor or the parser as an object.
    it('reads a note as the text it holds, even where that is JSON', async () => {
        await getNote('data.json');
        expect(client.get.mock.calls[0][1]).toMatchObject({ responseType: 'text' });
    });

    it('saves a note to its encoded path', async () => {
        await addNote(ODD_PATH, 'content');
        expect(client.put.mock.calls[0][0]).toBe(`/notes/${ENCODED_ODD_PATH}`);
    });

    // In the body, where a path and a name are as they are.
    it('asks for a rename by the file and its new name, and gives what was renamed', async () => {
        client.post.mockResolvedValueOnce({ data: { renames: [{ from: 'notes/old#1.md', to: ODD_PATH }], commit: 'c' } });
        expect(await renameNote('notes/old#1.md', 'name#draft?100%.md')).toEqual([['notes/old#1.md', ODD_PATH]]);
        expect(client.post).toHaveBeenCalledWith('/v2/renames', { path: 'notes/old#1.md', name: 'name#draft?100%.md', dry_run: false });

        client.post.mockResolvedValueOnce({ data: { renames: [], commit: null } });
        expect(await renameNote('notes/old#1.md', 'old#1.md', true)).toEqual([]);
        expect(client.post).toHaveBeenLastCalledWith('/v2/renames', { path: 'notes/old#1.md', name: 'old#1.md', dry_run: true });
    });

    // In the body, where a path is as it is.
    it('asks for a move by the note and the folder it goes in, and gives what was renamed', async () => {
        client.post.mockResolvedValueOnce({ data: { renames: [{ from: 'a#1.md', to: 'b/a#1.md' }], commit: 'c' } });
        expect(await moveNote('a#1.md', 'b')).toEqual([['a#1.md', 'b/a#1.md']]);
        expect(client.post).toHaveBeenCalledWith('/v2/note-moves', { path: 'a#1.md', folder: 'b', dry_run: false });

        client.post.mockResolvedValueOnce({ data: { renames: [], commit: null } });
        expect(await moveNote('a#1.md', '', true)).toEqual([]);
        expect(client.post).toHaveBeenLastCalledWith('/v2/note-moves', { path: 'a#1.md', folder: '', dry_run: true });
    });

    it('asks for a task\'s move as for a note\'s, of the task tree', async () => {
        client.post.mockResolvedValueOnce({ data: { renames: [{ from: '.tasks/a.md', to: '.tasks/b/a.md' }], commit: 'c' } });
        expect(await moveTask('.tasks/a.md', '.tasks/b.md')).toEqual([['.tasks/a.md', '.tasks/b/a.md']]);
        expect(client.post).toHaveBeenLastCalledWith('/v2/task-moves', { path: '.tasks/a.md', parent: '.tasks/b.md', dry_run: false });
    });

    it('asks for changes to the day plans together, and gives what moried wrote', async () => {
        const changed = { commit: 'c', months: ['2026-10', '2026-11'], left_out: [] };
        client.post.mockResolvedValueOnce({ data: changed });
        const changes = [{ kind: 'move', from: '2026-10-31', to: '2026-11-01', task: 'a', position: 0 }] as const;
        expect(await changePlans(changes)).toEqual(changed);
        expect(client.post).toHaveBeenLastCalledWith('/v2/plan-changes', { changes });
    });

    it('asks for a task\'s deletion by its path, in the body', async () => {
        client.post.mockResolvedValueOnce({ data: { commit: 'c' } });
        await deleteTask('.tasks/a#1.md');
        expect(client.post).toHaveBeenLastCalledWith('/v2/task-deletions', { path: '.tasks/a#1.md' });
    });

    // moried reads each task of the request as its path and its task, and refuses the whole
    // request over any other key: the quick add hands it the writes of an outline, which name
    // their UUID and title besides.
    it('asks for new tasks by each one\'s path and what it is to hold, and nothing else', async () => {
        client.post.mockResolvedValueOnce({ data: { commit: 'c', tasks: [] } });
        const task = { title: 'Step', status: { kind: 'todo' } } as const;
        const write = { uuid: '00000000-0000-4000-8000-000000000001', path: '.tasks/00000000-0000-4000-8000-000000000001.md', title: 'Step', task };
        await createTasks([write]);
        expect(client.post).toHaveBeenLastCalledWith('/v2/tasks', { tasks: [{ path: write.path, task }] });
    });

    it('deletes a note by its encoded path', async () => {
        await deleteNote(ODD_PATH);
        expect(client.delete).toHaveBeenCalledWith(`/notes/${ENCODED_ODD_PATH}`, undefined);
    });

    // In the query: moried lists the headers a browser on another origin may send, and
    // `If-Match` is not one.
    it('names the version a deletion is of, where it has one', async () => {
        await deleteNote('.mory/task-assessment.md', '"v1"');
        expect(client.delete).toHaveBeenLastCalledWith('/notes/.mory/task-assessment.md', { params: { version: '"v1"' } });
        client.post.mockResolvedValueOnce({ data: { commit: 'c' } });
        await deleteTask('.tasks/a.md', '"v1"');
        expect(client.post).toHaveBeenLastCalledWith('/v2/task-deletions', { path: '.tasks/a.md', version: '"v1"' });
    });

    it('asks whether a path exists by its encoded path', async () => {
        await noteExists(ODD_PATH);
        expect(client.head.mock.calls[0][0]).toBe(`/v2/files/${ENCODED_ODD_PATH}`);
    });

    // A save is checked against the version it was read at, and the next against the one it left.
    it('reads a task with the version it was read at', async () => {
        client.get.mockResolvedValue({
            status: 200,
            data: '---\ntask:\n    status:\n        kind: todo\n---\n\n# Step\n',
            headers: { etag: '"v1"' },
        });
        const [, task] = await getTask('.tasks/00000000-0000-4000-8000-000000000001.md');
        expect(task?.etag).toBe('"v1"');
    });

    it('gives the version a checked save left', async () => {
        client.put.mockResolvedValue({ status: 200, data: true, headers: { etag: '"v2"' } });
        await expect(saveFileChecked('.tasks/a.md', 'text', '"v1"')).resolves.toBe('"v2"');
    });

    // moried gives a new note its `created_at`, and answers with the note where it wrote other
    // than it was sent.
    it('gives the note a checked save wrote, and its version', async () => {
        const stamped = '---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# Note\n';
        client.put.mockResolvedValue({ status: 200, data: { content: stamped }, headers: { etag: 'W/"v1"' } });
        await expect(saveNoteChecked('a.md', '# Note\n', 'absent')).resolves.toEqual({ version: '"v1"', content: stamped });
        expect(client.put.mock.calls[0]).toEqual(['/notes/a.md', { Save: { content: '# Note\n', message: 'Update a.md', expected_etag: 'absent' } }]);

        client.put.mockResolvedValue({ status: 200, data: { content: null }, headers: { etag: '"v2"' } });
        await expect(saveNoteChecked('a.md', stamped, '"v1"')).resolves.toEqual({ version: '"v2"', content: stamped });
    });

    it('reads a file\'s version as the text it holds, even where that is JSON', async () => {
        client.get.mockResolvedValue({ status: 200, data: '{}\n', headers: { etag: '"v1"' } });
        expect(await getFile('.mory/plans/2026-10.yaml')).toEqual({ content: '{}\n', etag: '"v1"' });
        expect(client.get.mock.calls[0][1]).toMatchObject({ responseType: 'text' });
    });

    // nginx marks the ETag weak when it gzips a file, while a 304 the browser's cache got for it
    // carries moried's own: one version, held in one spelling.
    it('holds a version without the weak mark a compressing proxy puts on it', async () => {
        client.get.mockResolvedValue({ status: 200, data: '# Note\n', headers: { etag: 'W/"v1"' } });
        expect((await getFile('.mory/task-assessment.md')).etag).toBe('"v1"');
        client.get.mockResolvedValue({
            status: 200,
            data: '---\ntask:\n    status:\n        kind: todo\n---\n\n# Step\n',
            headers: { etag: 'W/"v1"' },
        });
        const [etag, task] = await getTask('.tasks/00000000-0000-4000-8000-000000000001.md');
        expect([etag, task?.etag]).toEqual(['"v1"', '"v1"']);
        client.put.mockResolvedValue({ status: 200, data: true, headers: { etag: 'W/"v2"' } });
        await expect(saveFileChecked('.tasks/a.md', 'text', '"v1"')).resolves.toBe('"v2"');
    });

    // moried names one for every file it serves, but what stands between may drop it, and a file
    // held as read at a version it was not would be saved over unchecked.
    it('gives no version where the answer names none, or a blank one', async () => {
        client.get.mockResolvedValue({ status: 200, data: '# Note\n', headers: {} });
        expect(await getFile('notes/note.md')).toEqual({ content: '# Note\n', etag: undefined });
        client.get.mockResolvedValue({ status: 200, data: '# Note\n', headers: { etag: '' } });
        expect((await getFile('notes/note.md')).etag).toBeUndefined();
        client.get.mockResolvedValue({
            status: 200,
            data: '---\ntask:\n    status:\n        kind: todo\n---\n\n# Step\n',
            headers: { etag: '' },
        });
        const [etag, task] = await getTask('.tasks/00000000-0000-4000-8000-000000000001.md');
        expect([etag, task?.etag]).toEqual([undefined, undefined]);
    });

    it('keeps the slashes of an ordinary path', async () => {
        await getNote('projects/garden-plan/watering.md');
        expect(client.get.mock.calls[0][0]).toBe('/notes/projects/garden-plan/watering.md');
    });
});


describe('legacy task archive', () => {
    const data = 'tasks:\n    backlog: []\n    scheduled: {}\ngroups: []\n';

    // `{"tasks": ...}` is YAML too, and axios would hand it over parsed, which `YAML.parse` throws on.
    it('reads the archive as the text it holds', async () => {
        client.get.mockResolvedValue({ status: 200, data, headers: { etag: 'archive' } });
        await getTaskData();
        expect(client.get.mock.calls[0][1]).toMatchObject({ responseType: 'text' });
    });

    it('reads the renamed archive first', async () => {
        client.get.mockResolvedValue({ status: 200, data, headers: { etag: 'archive' } });
        const [etag, archive] = await getTaskData();
        expect(etag).toBe('archive');
        expect(archive?.tasks.backlog).toEqual([]);
        expect(client.get.mock.calls[0][0]).toBe('/v2/files/.mory/tasks-v1.yaml');
        expect(client.get).toHaveBeenCalledTimes(1);
    });

    it('never reads task settings as legacy task data', async () => {
        client.get.mockRejectedValue({ isAxiosError: true, response: { status: 404 } });
        await expect(getTaskData()).rejects.toMatchObject({ response: { status: 404 } });
        expect(client.get).toHaveBeenCalledTimes(1);
        expect(client.get.mock.calls[0][0]).toBe('/v2/files/.mory/tasks-v1.yaml');
    });

    it('does not create a file when neither path exists', async () => {
        client.get.mockRejectedValue({ isAxiosError: true, response: { status: 404 } });
        await expect(getTaskData()).rejects.toMatchObject({ response: { status: 404 } });
        expect(client.put).not.toHaveBeenCalled();
    });

    it('does not fall back after an authorization failure', async () => {
        client.get.mockRejectedValue({ isAxiosError: true, response: { status: 401 } });
        await expect(getTaskData()).rejects.toMatchObject({ response: { status: 401 } });
        expect(client.get).toHaveBeenCalledTimes(1);
    });
});

describe('refusalOf', () => {
    // A path taken, or one naming no file, is something the user can mend once told which.
    it('gives the reason moried answers a refused write with', () => {
        const error = { isAxiosError: true, message: 'Request failed with status code 409', response: { status: 409, data: 'dir is a directory' } };
        expect(refusalOf(error)).toBe('dir is a directory');
        expect(refusalOf({ ...error, response: { status: 400, data: '/x has an empty component' } })).toBe('/x has an empty component');
    });

    // axum answers a body that does not deserialize into what the route reads -- an unknown field,
    // a value of the wrong type -- with 422 and why, as text.
    it('gives the reason moried answers a request it cannot read with', () => {
        const unread = 'Failed to deserialize the JSON body into the target type: change.bogus: unknown field `bogus`';
        expect(refusalOf({ isAxiosError: true, response: { status: 422, data: unread } })).toBe(unread);
    });

    it('gives nothing for a failure that is not a refusal', () => {
        expect(refusalOf({ isAxiosError: true, response: { status: 500, data: 'oops' } })).toBeUndefined();
        expect(refusalOf({ isAxiosError: true, response: { status: 409, data: '' } })).toBeUndefined();
        expect(refusalOf({ isAxiosError: true })).toBeUndefined();
        expect(refusalOf(new Error('offline'))).toBeUndefined();
    });
});
