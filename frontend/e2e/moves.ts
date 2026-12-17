import { moved } from './creation';

// A stand-in for how moried lays out a move or a rename and refuses one (`backend/src/note_moves.rs`
// and `task_moves.rs`, made by `commit_move` and `commit_rename_in_place`), for the mocked backend
// to answer `POST /v2/note-moves`, `/v2/renames` and `/v2/task-moves` with: what it renamed, or the
// status and the reason moried gives. moried's own tests hold the real one; this follows it rule
// for rule, as far as a spec can reach, so that a spec passes only on what moried does. A rename
// of calendar settings is not checked for what they hold.

export type Rename = { from: string; to: string };
export type Answer = { renames: Rename[] } | { status: number; body: string };

// Why a move or a rename is not made: 409 for one moried refuses, 400 for a path no file can have.
class Refused extends Error {
    constructor(message: string, readonly status = 409) {
        super(message);
    }
}

const TASKS_DIR = '.tasks/';
const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

// As Rust's `{:?}` quotes a name.
const quoted = (text: string) => JSON.stringify(text);

const nameOf = (path: string) => path.slice(path.lastIndexOf('/') + 1);

// The last extension removed, a dotfile's own name left alone (`strip_extension`).
function stripExtension(path: string): string {
    const dot = path.lastIndexOf('.');
    return dot > path.lastIndexOf('/') + 1 ? path.slice(0, dot) : path;
}

// Any part beginning with a dot, as the application's own directories do (`is_hidden`).
const isHidden = (path: string) => path.split('/').some((segment) => segment.startsWith('.'));

// Only a Markdown file, by its type, covers the directory named as it is (`cover_of`).
function coverOf(path: string): string | null {
    const name = nameOf(path);
    const dot = name.lastIndexOf('.');
    return dot > 0 && /^(?:md|markdown)$/i.test(name.slice(dot + 1)) ? stripExtension(path) : null;
}

// The file name's stem, as Rust's `rsplit_once('.')` cuts it.
function stemOf(file: string): string {
    const dot = file.lastIndexOf('.');
    return dot < 0 ? file : file.slice(0, dot);
}

const TREE_ADVICE = 'A task\'s file name must end with a UUIDv4 -- `<uuid>.md` or `readable-name-<uuid>.md` -- and every directory under `.tasks/` must be a bare UUIDv4 naming its parent task. The task tree is derived from these paths.';

// Why a path below `.tasks/` is not named as the task tree needs, if it is not (`check_tree_naming`).
function treeNamingFault(rest: string): string | null {
    const components = rest.split('/');
    const file = components.pop() as string;
    const directory = components.find((component) => !UUID_V4.test(component));
    if (directory !== undefined) {
        return `The directory ${quoted(directory)} is not a UUIDv4. ${TREE_ADVICE}`;
    }
    const stem = stemOf(file);
    return stem.length >= 36 && UUID_V4.test(stem.slice(-36)) ? null : `The file name ${quoted(file)} does not end with a UUIDv4. ${TREE_ADVICE}`;
}

export const inTaskTree = (path: string) => path.startsWith(TASKS_DIR) && treeNamingFault(path.slice(TASKS_DIR.length)) === null;

function uuidOf(path: string): string | null {
    return inTaskTree(path) ? stemOf(nameOf(path)).slice(-36) : null;
}

// The directory a task's subtasks are in: beside its file, named by its UUID alone.
export function taskDirectoryOf(path: string): string | null {
    const uuid = uuidOf(path);
    return uuid === null ? null : `${path.slice(0, path.lastIndexOf('/'))}/${uuid}`;
}

function separator(given: string): void {
    if (given.includes('\\')) {
        throw new Refused(`"${given}" holds a backslash, which Git for Windows reads as a separator between folders. Use another character, or a slash to put a file in a folder.`);
    }
}

function folderOf(folder: string): string {
    const trimmed = folder.trim().replace(/^\/+|\/+$/g, '');
    if (trimmed === '') {
        return trimmed;
    }
    if (trimmed.split('/').some((segment) => segment === '' || segment === '.' || segment === '..')) {
        throw new Refused(`${trimmed} is no folder's path.`);
    }
    separator(trimmed);
    if (isHidden(trimmed)) {
        throw new Refused(`${trimmed} is not in the note tree: the application's own directories are laid out as their readers need.`);
    }
    return trimmed;
}

// The renames taking the file at `path` to `newPath` with what is in the directory it covers
// (`relocate`). `files` is sorted, as moried's set of paths is.
function relocate(files: string[], path: string, newPath: string, cover: (path: string) => string | null): Rename[] {
    const renames = [{ from: path, to: newPath }];
    // A file there is refused by making the renames, as the file there.
    if (files.includes(newPath)) {
        return renames;
    }
    const rivalFor = (directory: string) => files.find((file) => file !== path && cover(file) === directory);
    const holds = (directory: string) => files.some((file) => file.startsWith(`${directory}/`));
    const oldDirectory = cover(path);
    const newDirectory = cover(newPath);
    if (oldDirectory !== null && newDirectory === null) {
        if (holds(oldDirectory) && rivalFor(oldDirectory) === undefined) {
            throw new Refused(`${path} has files under it, in ${oldDirectory}/, and as ${newPath} it is no note, so they would be left in a folder. Move them elsewhere first.`);
        }
        return renames;
    }
    if (newDirectory !== null && oldDirectory === null) {
        if (holds(newDirectory)) {
            throw new Refused(`There is already a directory at ${newDirectory}.`);
        }
        return renames;
    }
    if (oldDirectory === null || newDirectory === null || oldDirectory === newDirectory) {
        return renames;
    }
    const carried = files.filter((file) => file.startsWith(`${oldDirectory}/`));
    if (carried.length > 0) {
        const rival = rivalFor(oldDirectory);
        if (rival !== undefined) {
            throw new Refused(`${rival} has ${oldDirectory} for what is under it too, so which of the two the files there are under is not known. Rename one of them first.`);
        }
        const taker = rivalFor(newDirectory);
        if (taker !== undefined) {
            throw new Refused(`${taker} already has ${newDirectory} for what is under it.`);
        }
    }
    const leaves = (file: string) => file === path || file.startsWith(`${oldDirectory}/`);
    if (files.some((file) => file.startsWith(`${newDirectory}/`) && !leaves(file))) {
        throw new Refused(`There is already a directory at ${newDirectory}.`);
    }
    return [...renames, ...carried.map((file) => ({ from: file, to: newDirectory + file.slice(oldDirectory.length) }))];
}

// A note moved under the note at `parent`, or into `folder` (`note_moves::plan`).
function notePlan(files: string[], path: string, parent: string | undefined, folder: string): Rename[] {
    if (isHidden(path)) {
        throw new Refused(`${path} is not in the note tree: the application's own directories are laid out as their readers need.`);
    }
    let directory: string;
    if (parent !== undefined) {
        if (!files.includes(parent)) {
            throw new Refused(`There is no note at ${parent} to move it under.`);
        }
        const covered = isHidden(parent) ? null : coverOf(parent);
        if (covered === null) {
            throw new Refused(`${parent} cannot have a note under it.`);
        }
        directory = covered;
    }
    else {
        directory = folderOf(folder);
    }
    const newPath = directory === '' ? nameOf(path) : `${directory}/${nameOf(path)}`;
    if (newPath === path) {
        return [];
    }
    const own = coverOf(path);
    if (own !== null && (directory === own || directory.startsWith(`${own}/`))) {
        throw new Refused('A note cannot be moved under itself or a note under it.');
    }
    return relocate(files, path, newPath, coverOf);
}

// A task moved under the task at `parent`, or to the top for none (`task_moves::plan`).
function taskPlan(files: string[], path: string, parent: string | undefined, folder: string): Rename[] {
    const trimmed = folder.replace(/^\/+|\/+$/g, '');
    if (parent === undefined && trimmed !== '') {
        throw new Refused(`A task goes under another task, or to the top of the task tree, and into no folder such as ${folder}: its place is named by its parent's UUID.`);
    }
    const oldDirectory = taskDirectoryOf(path);
    if (oldDirectory === null) {
        throw new Refused(`${path} is not in the task tree: a task's file is under .tasks/ and its name ends with a UUIDv4.`);
    }
    let newPath = `${TASKS_DIR}${nameOf(path)}`;
    if (parent !== undefined) {
        if (!files.includes(parent)) {
            throw new Refused(`There is no task at ${parent} to move it under.`);
        }
        const directory = taskDirectoryOf(parent);
        if (directory === null) {
            throw new Refused(`${parent} is not in the task tree.`);
        }
        if (parent === path || parent.startsWith(`${oldDirectory}/`)) {
            throw new Refused('A task cannot be moved under itself or one of its own subtasks.');
        }
        newPath = `${directory}/${nameOf(path)}`;
    }
    return newPath === path ? [] : relocate(files, path, newPath, taskDirectoryOf);
}

// Why a rename gives a task another UUID, if it does (`task_moves::keeping`).
function keeping(files: string[], from: string, to: string): void {
    const uuid = uuidOf(from);
    if (uuid === null || !to.startsWith(TASKS_DIR)) {
        return;
    }
    const name = nameOf(from);
    const kept = name.slice(stemOf(name).length - uuid.length);
    const mended = `${uuid}.md`;
    if (uuidOf(to) === uuid && (to.endsWith(kept) || to.endsWith(mended))) {
        return;
    }
    const loose = !from.endsWith('.md') && !files.some((file) => file.startsWith(`${taskDirectoryOf(from)}/`));
    if (loose && uuidOf(to) === null) {
        return;
    }
    const ending = kept === mended ? `\`${kept}\`` : `\`${kept}\`, or \`${mended}\``;
    throw new Refused(loose
        ? `${from} is drawn in the task tree by its UUID, though no day plan or task tool reads it as a task. A rename gives it no other: its name goes on ending with ${ending}, or ends with no UUID, to leave the task tree.`
        : `A task's file name under ${TASKS_DIR} goes on ending with ${ending}: its UUID as it is spelt, and its extension. Day plans name it by that UUID and read a task only from a \`.md\` file, and its subtasks live in the directory the UUID names, letter for letter. Change only the readable name before the UUID; to put the task elsewhere in the tree, use Change Parent in the web app's task editor, or move_task.`);
}

// A file given the name `name` where it stands (`note_moves::rename`).
function renamePlan(files: string[], path: string, name: string): Rename[] {
    const named = name.trim();
    if (named === '' || named === '.' || named === '..') {
        throw new Refused(`${quoted(named)} is no file's name.`);
    }
    if (named.includes('/')) {
        throw new Refused(`A name holds no slash, as ${quoted(named)} does: a rename gives a file another name where it stands. To put it elsewhere, move it.`);
    }
    separator(named);
    const newPath = `${path.slice(0, path.lastIndexOf('/') + 1)}${named}`;
    if (newPath === path) {
        return [];
    }
    if (!isHidden(path) && isHidden(newPath)) {
        throw new Refused(`A name beginning with a dot leaves ${newPath} out of the note tree, as the application's own directories are, with what is under it. Give it a name without one.`);
    }
    if (isHidden(path) && !isHidden(newPath)) {
        throw new Refused(`${path} is out of the note tree, as a name beginning with a dot is, and a rename does not bring it in, nor what is under it. Do that with Git.`);
    }
    if (path.startsWith(TASKS_DIR)) {
        keeping(files, path, newPath);
        const fault = newPath.endsWith('.md') ? treeNamingFault(newPath.slice(TASKS_DIR.length)) : null;
        if (fault !== null) {
            throw new Refused(fault);
        }
        return [{ from: path, to: newPath }];
    }
    return isHidden(path) ? [{ from: path, to: newPath }] : relocate(files, path, newPath, coverOf);
}

// Why `path` names no one file, if it does not (`check_path`): answered 400.
function badPath(path: string): string | null {
    if (path === '') {
        return 'A path is required';
    }
    for (const component of path.split('/')) {
        if (component === '') {
            return `${path} has an empty component: a path is relative to the repository root, and names a file rather than a directory`;
        }
        if (component === '.' || component === '..' || component.toLowerCase() === '.git') {
            return `${path} must not contain ., .. or .git`;
        }
    }
    return null;
}

// What making `renames` in order meets (`stage_renames`): a path no file can have, a file or a
// directory in the way, or a file gone.
function staged(files: string[], renames: Rename[]): Answer {
    for (const { to } of renames) {
        const bad = badPath(to);
        if (bad !== null) {
            return { status: 400, body: bad };
        }
    }
    const index = new Set(files);
    for (const { from, to } of renames) {
        if (!index.delete(from)) {
            return { status: 404, body: '' };
        }
        const taken = [...index].sort().find((file) => file === to || file.startsWith(`${to}/`) || to.startsWith(`${file}/`));
        if (taken !== undefined) {
            return { status: 409, body: taken === to ? `${to} already exists` : taken.startsWith(`${to}/`) ? `${to} is a directory` : `${taken} is a file, so ${to} cannot be created under it` };
        }
        index.add(to);
    }
    return { renames };
}

function answered(lay: () => Rename[], files: string[]): Answer {
    try {
        const renames = lay();
        return renames.length === 0 ? { renames } : staged(files, renames);
    }
    catch (error) {
        if (!(error instanceof Refused)) {
            throw error;
        }
        return { status: error.status, body: error.message };
    }
}

// A move of a note or a task, as moried answers one, among `contents`, the files by path.
export function move(contents: Map<string, string>, tree: 'notes' | 'tasks', body: { path: string; parent?: string | null; folder?: string | null }): Answer {
    const files = [...contents.keys()].sort();
    const parent = body.parent ?? undefined;
    const folder = body.folder ?? undefined;
    // What the request says is read before the repository is.
    if (parent !== undefined && folder !== undefined) {
        return { status: 400, body: 'Give the note to put it under, or the folder to put it in, not both.' };
    }
    if (tree === 'tasks' && parent === undefined && (folder ?? '').replace(/^\/+|\/+$/g, '') !== '') {
        return answered(() => taskPlan(files, body.path, parent, folder ?? ''), files);
    }
    if (!contents.has(body.path)) {
        return { status: 404, body: '' };
    }
    return answered(() => (tree === 'notes' ? notePlan : taskPlan)(files, body.path, parent, folder ?? ''), files);
}

// A rename where the file stands, as moried answers one.
export function rename(contents: Map<string, string>, body: { path: string; name: string }): Answer {
    const files = [...contents.keys()].sort();
    const content = contents.get(body.path);
    if (content === undefined) {
        return { status: 404, body: '' };
    }
    return answered(() => {
        const renames = renamePlan(files, body.path, body.name);
        const refused = renames.length === 0 ? undefined : moved(renames[0].from, renames[0].to, content);
        if (refused !== undefined) {
            throw new Refused(refused);
        }
        return renames;
    }, files);
}
