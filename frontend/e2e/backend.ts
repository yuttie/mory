import type { BrowserContext } from '@playwright/test';
import YAML from 'yaml';
import { createHash } from 'node:crypto';
import { changePlans, Refused, type Change } from './plan-changes';
import { CREATED_AT, held } from './creation';
import { inTaskTree, move, rename, taskDirectoryOf } from './moves';
import { NEW_TASKS, NOTE_SAVE, TASK_CHANGE, TASK_DELETION, readBody, versionNamed } from './bodies';
import { type TaskBody, changed as changedTask, composed as composedTask, readsAlike } from './task-changes';
import { changedTable, givenTo, tableOf } from './tables';
import type { TableChange } from '../src/tables';

// The backend origin the e2e run pins. `.env` is untracked, so CI has no
// VITE_APP_API_URL of its own: `playwright.config.ts` hands this value to the dev
// server, and the tests intercept the same origin instead of reaching a backend.
export const API_URL = 'http://localhost:3030/api/';

// A session token the app accepts. It is never checked: the tests answer every request themselves.
export const TOKEN = 'eyJhbGciOiJub25lIn0.eyJzdWIiOiJlMmUiLCJlbWFpbCI6ImVAZS5pbnZhbGlkIiwiZXhwIjo0MTAyNDQ0ODAwfQ.';

// Opens every page of the context signed in, as a stored session would.
export async function signIn(context: BrowserContext): Promise<void> {
    await context.addInitScript((token) => {
        window.localStorage.setItem('token', JSON.stringify(token));
    }, TOKEN);
}

// A UUIDv4 told apart by `n`: a task whose file is not named with one is left out of the tree.
export function uuid(n: number): string {
    return `${String(n).padStart(8, '0')}-0000-4000-8000-000000000000`;
}

// The type moried lists a file as, by its extension: a medium's or a table's own, and Markdown for any other: the
// tests tell the rest apart by their paths, never by their type.
const MEDIA_TYPES: Record<string, string> = {
    png: 'image/png',
    jpg: 'image/jpeg',
    mp4: 'video/mp4',
    pdf: 'application/pdf',
    csv: 'text/csv',
};

function mimeTypeOf(path: string): string {
    return MEDIA_TYPES[path.slice(path.lastIndexOf('.') + 1).toLowerCase()] ?? 'text/markdown';
}

export interface Repository {
    // Every note written, whole: by a save of a file, and by a task made or changed, as the
    // stand-in for moried left it.
    writes: { path: string; content: string }[];
    // What the task views asked moried to change, and to make, each request's tasks together.
    taskChanges: { path: string; change: TaskBody }[];
    taskCreations: { path: string; task: TaskBody }[][];
    renames: { from: string; to: string }[];
    // The renames made together, as one commit: those of each move of a note or a task.
    moves: { from: string; to: string }[][];
    // The changes to the day plans asked for together, as one commit.
    planChanges: Change[][];
    deletes: string[];
    // The changes to the rows of a table asked for together, as one commit.
    tableChanges: { path: string; changes: TableChange[] }[];
}

// When each file named was last changed, for a test of what is listed by it. Every other file was
// changed at one moment, the same for all.
//
// `zone` is the one moried reads a time without an offset in. Without it, moried answers as one
// too old to say, and the app keeps to the browser's.
//
// `unversioned` lists the files as a moried too old to give each one's version does. It is read
// at each listing, so a test can set it as the moried answering changes.
export interface MockOptions {
    times?: Record<string, string>;
    zone?: string;
    unversioned?: boolean;
}

// A repository of notes, listed with the metadata their frontmatter holds, so a write shows up in
// the listing the way the backend would show it.
export async function mockBackend(
    context: BrowserContext,
    notes: Record<string, string>,
    options: MockOptions = {},
): Promise<Repository> {
    const files = new Map(Object.entries(notes));
    const repository: Repository = { writes: [], renames: [], moves: [], planChanges: [], taskChanges: [], taskCreations: [], deletes: [], tableChanges: [] };
    let commit = 1;
    const commitId = () => String(commit).padStart(40, '0');
    // Every version handed out, by its ETag, with what it named, as moried reads a version named
    // from the blobs the repository keeps.
    const versions = new Map<string, string>();
    const etagOf = (content: string) => {
        const etag = `"${createHash('sha1').update(content).digest('hex')}"`;
        versions.set(etag, content);
        return etag;
    };
    // What a change's version names (`content_at_version`).
    const contentAt = (version: string) => {
        const named = versionNamed(version);
        return named === undefined ? undefined : versions.get(named);
    };
    // Whether a version a deletion or a save names is the one a file is at, as moried compares the
    // two (`models::same_version`). A query without one names none; a blank one names no version
    // the file is at.
    const atVersion = (version: string | null | undefined, current: string) =>
        version == null || versionNamed(version) === etagOf(current);

    await signIn(context);
    await context.route(`${API_URL}**`, async (route) => {
        const request = route.request();
        const path = decodeURIComponent(new URL(request.url()).pathname);
        if (path === '/api/v2/entries') {
            const entries = [...files].map(([notePath, content]) => {
                // A note need not have frontmatter; the backend lists one without it with no
                // metadata.
                const [, frontmatter, body] = content.startsWith('---\n')
                    ? content.split(/^---$/m)
                    : [undefined, undefined, content];
                const document = frontmatter === undefined ? null : YAML.parseDocument(frontmatter);
                return {
                    path: notePath,
                    size: content.length,
                    mime_type: mimeTypeOf(notePath),
                    metadata: document && document.errors.length === 0 ? document.toJSON() : null,
                    title: /^# (.*)$/m.exec(body)?.[1] ?? null,
                    time: options.times?.[notePath] ?? '2026-09-01T12:00:00+00:00',
                    ...(options.unversioned ? {} : { version: etagOf(content) }),
                };
            });
            await route.fulfill({ json: { kind: 'full', commit: commitId(), head: commitId(), entries } });
            return;
        }
        if (path === '/api/v2/zone') {
            await route.fulfill(options.zone === undefined ? { status: 404, json: {} } : { json: options.zone });
            return;
        }
        if (path === '/api/v2/commits/head') {
            await route.fulfill({ json: commitId() });
            return;
        }
        // As a moried that describes no images reports them: a health check takes itself as
        // current only once the report names the commit it checks.
        if (path === '/api/v2/search/images') {
            await route.fulfill({ json: { commit: commitId(), described: false, undescribed: [], shrunk: [] } });
            return;
        }
        if (path === '/api/v2/assess-task') {
            await route.fulfill({ json: { quality_score: 8, feedback: '', suggestions: [], note_suggestions: [] } });
            return;
        }
        if (path === '/api/login') {
            await route.fulfill({ json: TOKEN });
            return;
        }
        // Whether a path exists, as the rename dialog asks while the path is typed.
        if (path.startsWith('/api/v2/files/') && request.method() === 'HEAD') {
            await route.fulfill({ status: files.has(path.slice('/api/v2/files/'.length)) ? 200 : 404 });
            return;
        }
        if (path.startsWith('/api/v2/files/') && request.method() === 'GET') {
            const content = files.get(path.slice('/api/v2/files/'.length));
            if (content === undefined) {
                await route.fulfill({ status: 404, json: {} });
            }
            else {
                const etag = etagOf(content);
                // Any tag the header lists, read as every version is (`v2::holds_version`).
                const holds = (request.headers()['if-none-match'] ?? '').split(',').some((tag) => versionNamed(tag) === etag);
                await route.fulfill(holds
                    ? { status: 304, headers: { etag, 'access-control-expose-headers': 'ETag' } }
                    : { body: content, headers: { etag, 'access-control-expose-headers': 'ETag' }, contentType: 'text/plain' });
            }
            return;
        }
        // A note moved under another, into a folder, or to the top level, with the files in its
        // directory; a file given another name where it stands, a note with its children; and a
        // task moved under another, or to the top, with its subtasks. Each all of it or none, as
        // moried lays it out and refuses it (`moves.ts`).
        const moving = path === '/api/v2/note-moves' ? 'notes' : path === '/api/v2/task-moves' ? 'tasks' : path === '/api/v2/renames' ? 'rename' : null;
        if (moving !== null && request.method() === 'POST') {
            const body = request.postDataJSON();
            const answer = moving === 'rename' ? rename(files, body) : move(files, moving, body);
            if ('status' in answer) {
                await route.fulfill({ status: answer.status, body: answer.body, contentType: 'text/plain' });
                return;
            }
            const { renames } = answer;
            if (body.dry_run !== true && renames.length > 0) {
                const moved = renames.map(({ from }) => files.get(from) as string);
                renames.forEach(({ from }) => files.delete(from));
                renames.forEach(({ to }, i) => files.set(to, moved[i]));
                repository.renames.push(...renames);
                if (moving !== 'rename') {
                    repository.moves.push(renames);
                }
                commit += 1;
            }
            await route.fulfill({ json: { renames, commit: body.dry_run === true || renames.length === 0 ? null : commitId() } });
            return;
        }
        // A task changed as moried changes one: only what is named, of the note as it stands where
        // what it names is as it was in the version named.
        if (path === '/api/v2/task-changes' && request.method() === 'POST') {
            const read = readBody(request.postDataJSON(), TASK_CHANGE);
            if ('unread' in read) {
                await route.fulfill({ status: 422, body: read.unread, contentType: 'text/plain' });
                return;
            }
            const { path: task, version, change } = read.value as { path: string; version: string; change: TaskBody };
            // Held to the task tree before the note is looked for, as moried holds it
            // (`task_tools::task_path`): a `task:` block outside it makes no task, and a file in it
            // that is not a note holds none.
            if (!inTaskTree(task)) {
                await route.fulfill({ status: 409, body: `${JSON.stringify(task)} is not in the task tree, so a \`task:\` block there would not make it a task.`, contentType: 'text/plain' });
                return;
            }
            if (mimeTypeOf(task) !== 'text/markdown') {
                await route.fulfill({ status: 409, body: `${JSON.stringify(task)} is ${mimeTypeOf(task)}, not a note, so it holds no task to change.`, contentType: 'text/plain' });
                return;
            }
            const current = files.get(task);
            if (current === undefined) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            // The note as it stands is one of the versions a change can name.
            etagOf(current);
            const madeOf = contentAt(version);
            const content = changedTask(current, change);
            // A change the note already says all of passes whatever version it names, as it writes
            // nothing: one sent again finds its own change there.
            if (content !== current && (madeOf === undefined || !readsAlike(madeOf, current, change))) {
                await route.fulfill({ status: 412, json: {} });
                return;
            }
            repository.taskChanges.push({ path: task, change });
            if (content === current) {
                await route.fulfill({ json: { commit: null, task: { path: task, version: etagOf(current), content } } });
                return;
            }
            files.set(task, content);
            repository.writes.push({ path: task, content });
            commit += 1;
            await route.fulfill({ json: { commit: commitId(), task: { path: task, version: etagOf(content), content } } });
            return;
        }
        // Tasks made as moried makes them: all of them in one commit, or none where one is taken,
        // or is under a task that is neither there nor made before it among them.
        if (path === '/api/v2/tasks' && request.method() === 'POST') {
            const read = readBody(request.postDataJSON(), NEW_TASKS);
            if ('unread' in read) {
                await route.fulfill({ status: 422, body: read.unread, contentType: 'text/plain' });
                return;
            }
            const { tasks } = read.value as { tasks: { path: string; task: TaskBody }[] };
            const taken = tasks.find((task) => files.has(task.path));
            if (taken !== undefined) {
                await route.fulfill({ status: 409, body: `"${taken.path}" already exists.`, contentType: 'text/plain' });
                return;
            }
            const directoryOf = (name: string) => `${name.slice(0, name.lastIndexOf('/'))}/${name.replace(/\.[^./]+$/, '').slice(-36)}`;
            const there = [...files.keys()];
            const orphan = tasks.find((task) => {
                const directory = task.path.slice(0, task.path.lastIndexOf('/'));
                there.push(task.path);
                return directory !== '.tasks' && !there.some((name) => name !== task.path && directoryOf(name) === directory);
            });
            if (orphan !== undefined) {
                await route.fulfill({ status: 409, body: `"${orphan.path}" would be a subtask of a task that is not there.`, contentType: 'text/plain' });
                return;
            }
            repository.taskCreations.push(tasks);
            const written = tasks.map((task) => ({ path: task.path, content: composedTask(task.task, CREATED_AT) }));
            for (const write of written) {
                files.set(write.path, write.content);
                repository.writes.push(write);
            }
            commit += 1;
            await route.fulfill({ json: {
                commit: commitId(),
                tasks: written.map((write) => ({ ...write, version: etagOf(write.content) })),
            } });
            return;
        }
        // A task deleted as moried deletes one: not while anything is in the directory named by
        // its UUID, where its subtasks are.
        if (path === '/api/v2/task-deletions' && request.method() === 'POST') {
            const read = readBody(request.postDataJSON(), TASK_DELETION);
            if ('unread' in read) {
                await route.fulfill({ status: 422, body: read.unread, contentType: 'text/plain' });
                return;
            }
            const { path: task, version } = read.value as { path: string; version?: string };
            const current = files.get(task);
            if (current === undefined) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            // In moried's order (`commit_task_delete`): a file outside the tree is no task, and one
            // with anything under it is refused whatever version it is at.
            const directory = taskDirectoryOf(task);
            if (directory === null) {
                await route.fulfill({ status: 409, body: `${task} is not in the task tree: a task's file is under .tasks/ and its name ends with a UUIDv4.`, contentType: 'text/plain' });
                return;
            }
            const under = [...files.keys()].filter((name) => name.startsWith(`${directory}/`));
            if (under.length > 0) {
                await route.fulfill({
                    status: 409,
                    body: under.some(inTaskTree)
                        ? 'It has subtasks. Delete them, or move them elsewhere, first.'
                        : `It has files under it, in ${directory}/. Delete them, or move them elsewhere, first.`,
                    contentType: 'text/plain',
                });
                return;
            }
            // Only the version named, where one is: a task saved since is left.
            if (!atVersion(version, current)) {
                await route.fulfill({ status: 412, json: {} });
                return;
            }
            files.delete(task);
            repository.deletes.push(task);
            commit += 1;
            await route.fulfill({ json: { commit: commitId() } });
            return;
        }
        // The tables the notes declare, as the health check asks of them.
        if (path === '/api/v2/tables') {
            await route.fulfill({ json: { tables: [] } });
            return;
        }
        if (path.startsWith('/api/v2/tables/')) {
            const table = tableOf(files, path.slice('/api/v2/tables/'.length), etagOf);
            if (table === null) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            const etag = etagOf(JSON.stringify(table));
            const headers = { etag, 'access-control-expose-headers': 'ETag' };
            const json = givenTo(table, (new URL(request.url()).searchParams.get('holds') ?? '').split(','));
            await route.fulfill(versionNamed(request.headers()['if-none-match'] ?? '') === etag ? { status: 304, headers } : { json, headers });
            return;
        }
        // Rows changed as moried changes them, of the version they were counted in, all or none.
        if (path === '/api/v2/table-changes' && request.method() === 'POST') {
            const asked = request.postDataJSON() as { path: string; version: string; changes: TableChange[] };
            const table = tableOf(files, asked.path, etagOf);
            if (table === null || table.version !== asked.version) {
                await route.fulfill({ status: table === null ? 404 : 412, json: {} });
                return;
            }
            const answer = changedTable(table, asked.changes);
            if ('refused' in answer) {
                await route.fulfill({ status: 409, body: answer.refused, contentType: 'text/plain' });
                return;
            }
            repository.tableChanges.push({ path: asked.path, changes: asked.changes });
            for (const [csv, content] of answer.written) {
                files.set(csv, content);
                repository.writes.push({ path: csv, content });
            }
            commit += 1;
            await route.fulfill({ json: { commit: commitId(), version: tableOf(files, table.csv, etagOf)!.version, others: [], notes: [] } });
            return;
        }
        // The day plans changed as moried changes them, every change asked for or none, in one
        // commit: each month written is a write, as a save of it would be.
        if (path === '/api/v2/plan-changes' && request.method() === 'POST') {
            const { changes } = request.postDataJSON() as { changes: Change[] };
            const statusOf = (uuid: string) => {
                const task = [...files].find(([name]) => name.startsWith('.tasks/') && name.endsWith(`${uuid}.md`));
                if (task === undefined) {
                    return undefined;
                }
                const frontmatter = task[1].startsWith('---\n') ? YAML.parse(task[1].split(/^---$/m)[1]) : null;
                return frontmatter?.task?.status?.kind ?? 'backlog';
            };
            try {
                const { written, leftOut } = changePlans(files, changes, statusOf);
                for (const write of written) {
                    files.set(write.path, write.content);
                    repository.writes.push(write);
                }
                repository.planChanges.push(changes);
                if (written.length > 0) {
                    commit += 1;
                }
                await route.fulfill({ json: {
                    commit: written.length > 0 ? commitId() : null,
                    months: written.map((write) => write.path.slice('.mory/plans/'.length, -'.yaml'.length)),
                    left_out: leftOut,
                } });
            }
            catch (error) {
                if (!(error instanceof Refused)) {
                    throw error;
                }
                await route.fulfill({ status: 409, body: error.message, contentType: 'text/plain' });
            }
            return;
        }
        if (path.startsWith('/api/notes/')) {
            const notePath = path.slice('/api/notes/'.length);
            // As moried answers: `true` once deleted, and 404 for a path HEAD does not hold.
            if (request.method() === 'DELETE') {
                const current = files.get(notePath);
                if (current === undefined) {
                    await route.fulfill({ status: 404, json: {} });
                    return;
                }
                // Only the version the query names, where it names one.
                const version = new URL(request.url()).searchParams.get('version');
                if (!atVersion(version, current)) {
                    await route.fulfill({ status: 412, json: {} });
                    return;
                }
                files.delete(notePath);
                repository.deletes.push(notePath);
                commit += 1;
                await route.fulfill({ json: true });
                return;
            }
            if (request.method() === 'PUT') {
                const read = readBody(request.postDataJSON(), NOTE_SAVE);
                if ('unread' in read) {
                    await route.fulfill({ status: 422, body: read.unread, contentType: 'text/plain' });
                    return;
                }
                const save = (read.value as { Save: { content: string; expected_etag?: string } }).Save;
                const expected = save.expected_etag;
                const current = files.get(notePath);
                // Made only where there is none for `absent`, and only over the version named for
                // any other.
                if (expected !== undefined && (current === undefined ? expected !== 'absent' : !atVersion(expected, current))) {
                    await route.fulfill({ status: 412, json: {} });
                    return;
                }
                // As moried refuses to make a file in the task tree by a save, which writes whatever
                // it is sent (`task_moves::saving`): a task is made through `/v2/tasks`.
                if (current === undefined && notePath.startsWith('.tasks/')) {
                    await route.fulfill({
                        status: 409,
                        body: `"${notePath}" was not made: a file in .tasks/ is read as part of the task tree, and a task is made as one, which checks what it holds: with New task in the web app, or create_task. Make the task so, and copy into it what this was to hold.`,
                        contentType: 'text/plain',
                    });
                    return;
                }
                const sent = save.content;
                // As moried saves a note: given its `created_at` when it is made, and keeping it.
                const saved = held(notePath, sent, current);
                if ('refused' in saved) {
                    await route.fulfill({ status: 409, body: saved.refused, contentType: 'text/plain' });
                    return;
                }
                const { content } = saved;
                files.set(notePath, content);
                repository.writes.push({ path: notePath, content });
                commit += 1;
                // As moried answers a save: with the version it left, and with the text where it
                // wrote other than it was sent.
                await route.fulfill({
                    json: { content: content === sent ? null : content },
                    headers: { etag: etagOf(content), 'access-control-expose-headers': 'ETag' },
                });
                return;
            }
            const content = files.get(notePath);
            if (content === undefined) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            await route.fulfill({ body: content, contentType: 'text/markdown' });
            return;
        }
        await route.fulfill({ json: [] });
    });
    return repository;
}
