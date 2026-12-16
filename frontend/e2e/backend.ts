import type { BrowserContext } from '@playwright/test';
import YAML from 'yaml';
import { createHash } from 'node:crypto';
import { changePlans, Refused, type Change } from './plan-changes';
import { CREATED_AT, held } from './creation';
import { type TaskBody, changed as changedTask, composed as composedTask, readsAlike, unreadChange, unreadCreation } from './task-changes';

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

// The type moried lists a file as, by its extension: a medium's own, and Markdown for any other: the
// tests tell the rest apart by their paths, never by their type.
const MEDIA_TYPES: Record<string, string> = {
    png: 'image/png',
    jpg: 'image/jpeg',
    mp4: 'video/mp4',
    pdf: 'application/pdf',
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
    const repository: Repository = { writes: [], renames: [], moves: [], planChanges: [], taskChanges: [], taskCreations: [], deletes: [] };
    let commit = 1;
    const commitId = () => String(commit).padStart(40, '0');
    // Every version handed out, by the ID it names, with what it named, as moried reads a version
    // named from the blobs the repository keeps.
    const versions = new Map<string, string>();
    const etagOf = (content: string) => {
        const id = createHash('sha1').update(content).digest('hex');
        versions.set(id, content);
        return `"${id}"`;
    };
    // What a change's version names, read as moried reads one (`content_at_version`): the ID, weak
    // or strong, quoted or not, in either case.
    const contentAt = (version: string) => versions.get(version.replace(/^W\//, '').replace(/^"+|"+$/g, '').toLowerCase());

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
                await route.fulfill(request.headers()['if-none-match'] === etag
                    ? { status: 304, headers: { etag, 'access-control-expose-headers': 'ETag' } }
                    : { body: content, headers: { etag, 'access-control-expose-headers': 'ETag' }, contentType: 'text/plain' });
            }
            return;
        }
        // A note moved under another, into a folder, or to the top level, with the files in its
        // directory, all of it or none. A stand-in for what moried lays out, which its own tests
        // hold: the note keeps its name, and a file already at a path one of them would take
        // refuses the move.
        if (path === '/api/v2/note-moves' && request.method() === 'POST') {
            const { path: note, parent, folder, dry_run: dryRun } = request.postDataJSON() as { path: string; parent?: string | null; folder?: string; dry_run?: boolean };
            if (!files.has(note)) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            const withoutExtension = (name: string) => name.replace(/\.[^./]+$/, '');
            const directory = folder?.replace(/^\/+|\/+$/g, '') ?? (parent === undefined || parent === null ? '' : withoutExtension(parent));
            const to = (directory === '' ? '' : `${directory}/`) + note.slice(note.lastIndexOf('/') + 1);
            const renames = to === note ? [] : [
                { from: note, to },
                ...Array.from(files.keys())
                    .filter((name) => name.startsWith(`${withoutExtension(note)}/`))
                    .map((name) => ({ from: name, to: withoutExtension(to) + name.slice(withoutExtension(note).length) })),
            ];
            const taken = renames.find((rename) => files.has(rename.to));
            if (taken !== undefined) {
                await route.fulfill({ status: 409, body: `${taken.to} already exists`, contentType: 'text/plain' });
                return;
            }
            if (dryRun !== true && renames.length > 0) {
                for (const rename of renames) {
                    files.set(rename.to, files.get(rename.from) as string);
                    files.delete(rename.from);
                }
                repository.renames.push(...renames);
                repository.moves.push(renames);
                commit += 1;
            }
            await route.fulfill({ json: { renames, commit: dryRun === true || renames.length === 0 ? null : commitId() } });
            return;
        }
        // A file given another name where it stands, and a note of the note tree's children the
        // name with it, all of it or none: a stand-in for what moried lays out, as the move's
        // above is. A name holding a slash, or one in the way of a file there, is refused.
        if (path === '/api/v2/renames' && request.method() === 'POST') {
            const { path: file, name, dry_run: dryRun } = request.postDataJSON() as { path: string; name: string; dry_run?: boolean };
            if (!files.has(file)) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            const named = name.trim();
            if (named === '' || named.includes('/')) {
                await route.fulfill({ status: 409, body: 'A name holds no slash. To put it elsewhere, move it.', contentType: 'text/plain' });
                return;
            }
            const to = file.slice(0, file.lastIndexOf('/') + 1) + named;
            const withoutExtension = (name: string) => name.replace(/\.[^./]+$/, '');
            const covers = (name: string) => /\.(md|markdown)$/i.test(name) && !name.split('/').some((part) => part.startsWith('.'));
            const renames = to === file ? [] : [
                { from: file, to },
                ...(covers(file) && covers(to) ? Array.from(files.keys())
                    .filter((name) => name.startsWith(`${withoutExtension(file)}/`))
                    .map((name) => ({ from: name, to: withoutExtension(to) + name.slice(withoutExtension(file).length) })) : []),
            ];
            const taken = renames.find((rename) => files.has(rename.to) && !renames.some(({ from }) => from === rename.to));
            if (taken !== undefined) {
                await route.fulfill({ status: 409, body: `${taken.to} already exists`, contentType: 'text/plain' });
                return;
            }
            if (dryRun !== true && renames.length > 0) {
                const moved = renames.map(({ from }) => files.get(from) as string);
                renames.forEach(({ from }) => files.delete(from));
                renames.forEach(({ to }, i) => files.set(to, moved[i]));
                repository.renames.push(...renames);
                commit += 1;
            }
            await route.fulfill({ json: { renames, commit: dryRun === true || renames.length === 0 ? null : commitId() } });
            return;
        }
        // A task moved under another, or to the top, with the files in its directory, all of it or
        // none: a stand-in for what moried lays out, as the note's above is. A task's directory is
        // the one beside its file named by its UUID, whatever readable name the file carries.
        if (path === '/api/v2/task-moves' && request.method() === 'POST') {
            const { path: task, parent, dry_run: dryRun } = request.postDataJSON() as { path: string; parent: string | null; dry_run?: boolean };
            if (!files.has(task)) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            const directoryOf = (name: string) => `${name.slice(0, name.lastIndexOf('/'))}/${name.replace(/\.[^./]+$/, '').slice(-36)}`;
            const to = (parent === null ? '.tasks' : directoryOf(parent)) + task.slice(task.lastIndexOf('/'));
            const renames = to === task ? [] : [
                { from: task, to },
                ...Array.from(files.keys())
                    .filter((name) => name.startsWith(`${directoryOf(task)}/`))
                    .map((name) => ({ from: name, to: directoryOf(to) + name.slice(directoryOf(task).length) })),
            ];
            const taken = renames.find((rename) => files.has(rename.to));
            if (taken !== undefined) {
                await route.fulfill({ status: 409, body: `${taken.to} already exists`, contentType: 'text/plain' });
                return;
            }
            if (dryRun !== true && renames.length > 0) {
                for (const rename of renames) {
                    files.set(rename.to, files.get(rename.from) as string);
                    files.delete(rename.from);
                }
                repository.renames.push(...renames);
                repository.moves.push(renames);
                commit += 1;
            }
            await route.fulfill({ json: { renames, commit: dryRun === true || renames.length === 0 ? null : commitId() } });
            return;
        }
        // A task changed as moried changes one: only what is named, of the note as it stands where
        // what it names is as it was in the version named.
        if (path === '/api/v2/task-changes' && request.method() === 'POST') {
            const unread = unreadChange(request.postDataJSON());
            if (unread !== undefined) {
                await route.fulfill({ status: 422, body: unread, contentType: 'text/plain' });
                return;
            }
            const { path: task, version, change } = request.postDataJSON() as { path: string; version: string; change: TaskBody };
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
            const unread = unreadCreation(request.postDataJSON());
            if (unread !== undefined) {
                await route.fulfill({ status: 422, body: unread, contentType: 'text/plain' });
                return;
            }
            const { tasks } = request.postDataJSON() as { tasks: { path: string; task: TaskBody }[] };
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
            const { path: task, version } = request.postDataJSON() as { path: string; version?: string };
            const current = files.get(task);
            if (current === undefined) {
                await route.fulfill({ status: 404, json: {} });
                return;
            }
            // Only the version named, where one is: a task saved since is left.
            if (version !== undefined && version !== etagOf(current)) {
                await route.fulfill({ status: 412, json: {} });
                return;
            }
            const directory = `${task.slice(0, task.lastIndexOf('/'))}/${task.replace(/\.[^./]+$/, '').slice(-36)}/`;
            if ([...files.keys()].some((name) => name.startsWith(directory))) {
                await route.fulfill({ status: 409, body: 'It has subtasks. Delete them, or move them elsewhere, first.', contentType: 'text/plain' });
                return;
            }
            files.delete(task);
            repository.deletes.push(task);
            commit += 1;
            await route.fulfill({ json: { commit: commitId() } });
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
            if (request.method() === 'PUT' && 'Rename' in request.postDataJSON()) {
                const from = request.postDataJSON().Rename.from as string;
                const moved = files.get(from);
                // As moried answers a rename of a path HEAD does not hold, rather than create the
                // file empty: a rename from where a file no longer is would pass unnoticed.
                if (moved === undefined) {
                    await route.fulfill({ status: 404, json: {} });
                    return;
                }
                files.set(notePath, moved);
                files.delete(from);
                repository.renames.push({ from, to: notePath });
                commit += 1;
                await route.fulfill({ json: null });
                return;
            }
            // As moried answers: `true` once deleted, and 404 for a path HEAD does not hold.
            if (request.method() === 'DELETE') {
                const current = files.get(notePath);
                if (current === undefined) {
                    await route.fulfill({ status: 404, json: {} });
                    return;
                }
                // Only the version the query names, where it names one.
                const version = new URL(request.url()).searchParams.get('version');
                if (version !== null && version !== etagOf(current)) {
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
                const expected = request.postDataJSON().Save.expected_etag;
                const current = files.get(notePath);
                if (expected !== undefined && expected !== (current === undefined ? 'absent' : etagOf(current))) {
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
                const sent = request.postDataJSON().Save.content as string;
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
