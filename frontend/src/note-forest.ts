// The note tree's flavour of the shared path-forest rule.
//
// Where the task tree identifies a node by the UUID in its filename and treats a directory nothing
// covers as an anomaly, the note tree identifies a node by its path and lets such a directory
// become a node of its own. Both parenting styles then work in one tree without a second code
// path: `notes/proj/x.md` nests under a synthesized `notes/proj`, and `notes/<uuid>/x.md` nests
// under the file `notes/<uuid>.md` because that file covers the directory.
//
// Ordering is by recency, mixing directories and files, with a directory taking the newest time
// anywhere beneath it -- which is why the forest is built unsorted and sorted afterwards.

import type { ListEntry2 } from '@/api';
import type { Forest, ForestNode } from '@/forest';
import type { RouteLocationRaw } from 'vue-router';
import { flatten, sortForest } from '@/forest';
import type { PathForestPolicy } from '@/path-forest';
import { buildPathForest, stripExtension } from '@/path-forest';
import { compareInstantsDesc } from '@/utils';
import { routeForMime } from '@/file-route';

// The application's own directories -- `.tasks/`, `.mory/`, `.events/` -- are storage, not notes.
const HIDDEN_SEGMENT = /(^|\/)\./;

export interface NoteNode extends ForestNode {
    id: string;
    parent: string | null;
    path: string;
    // The last path segment: the filename for a file, the directory name for a directory.
    name: string;
    // What the row shows: the entry's title where it has one, otherwise the name.
    title: string;
    // `null` for a directory no file covers, which is the only kind of node with nothing behind it.
    entry: ListEntry2 | null;
    // This node's own commit time; empty for a synthesized directory, which has none.
    mtime: string;
    // The newest commit time in this node's subtree, including itself. What the tree sorts on.
    latest: string;
}

// The nested shape v-treeview consumes. `children` is absent, not empty, on a leaf.
export interface NoteTreeItem extends NoteNode {
    children?: NoteTreeItem[];
}

export function isHiddenPath(path: string): boolean {
    return HIDDEN_SEGMENT.test(path);
}

export function isDirectory(node: NoteNode): boolean {
    return node.entry === null;
}

function nameOf(path: string): string {
    return path.slice(path.lastIndexOf('/') + 1);
}

const notePolicy: PathForestPolicy<NoteNode> = {
    idOf: (entry) => entry.path,

    // Only a note may stand in for a directory, so `photo.jpg` does not swallow `photo/` while
    // `manage.md` does absorb `manage/`.
    coverOf: (entry) => (entry.mime_type === 'text/markdown' ? stripExtension(entry.path) : null),

    node: (entry, id, parent) => ({
        id,
        parent,
        path: entry.path,
        name: nameOf(entry.path),
        title: entry.title ?? nameOf(entry.path),
        entry,
        mtime: entry.time,
        latest: entry.time,
    }),

    directory: (path, id, parent) => ({
        id,
        parent,
        path,
        name: nameOf(path),
        title: nameOf(path),
        entry: null,
        mtime: '',
        latest: '',
    }),

    // No `sort`: `latest` is not known until the tree is linked.
};

// Whether a note can be given a child that the note tree then shows under it. Only a Markdown file
// covers a directory (`coverOf`), and the tree leaves out the application's own directories. The
// test is on the extension, not the MIME type, because a caller holding only a path has no entry;
// `.mkd`, whose type is `text/x-markdown`, is therefore refused rather than guessed at.
export function canHaveChildNote(path: string): boolean {
    return /\.(md|markdown)$/i.test(path)
        && !isHiddenPath(path)
        && path.split('/').every((segment) => segment !== '');
}

// Where a new note under `parentPath` goes: in the directory the parent covers, which is what
// makes `notePolicy` parent it -- `coverOf` read in the other direction.
export function childNotePath(parentPath: string, id: string): string {
    return `${stripExtension(parentPath)}/${id}.md`;
}

// The note `path` is a child of, as `notePolicy` parents it: the Markdown file covering the
// directory it is in, the first listed where two do, as the tree takes it. `null` for a note at
// the top level, and for one in a directory no note covers, which the tree draws under that
// directory rather than under a note.
export function parentNoteOf(entries: readonly ListEntry2[], path: string): string | null {
    const cut = path.lastIndexOf('/');
    if (cut === -1) {
        return null;
    }
    const directory = path.slice(0, cut);
    const parent = entries.find((entry) => notePolicy.coverOf(entry) === directory);
    return parent?.path ?? null;
}

// The renames that make the note at `path` a child of the note at `parent`, or a top-level note
// for `null`: its own first, then one for each file in the directory it covers, as the children
// of a note go where it goes. The note keeps its file name. Empty for a note already there.
//
// A move that cannot be made says why instead. moried refuses a rename onto a file, onto a
// directory, or under a file, and makes none of a move then, but only once it is asked, so each
// rename is tried here first against what the ones before it leave, for the picker to say why
// before the reader chooses. A directory already where the note's own would go is refused as
// well: nothing would be overwritten, but the note would take the files in it for children, and
// moving it back would carry them off with it.
export function noteMoves(
    entries: readonly ListEntry2[],
    path: string,
    parent: string | null,
): { moves: [string, string][] } | { refusal: string } {
    const name = nameOf(path);
    const newPath = parent === null ? name : `${stripExtension(parent)}/${name}`;
    if (newPath === path) {
        return { moves: [] };
    }
    if (parent !== null && !canHaveChildNote(parent)) {
        return { refusal: `${parent} cannot have a note under it.` };
    }

    const own = entries.find((entry) => entry.path === path);
    // What the note covers, for one that covers anything: an image's directory is not its own. For
    // one the listing does not hold yet, as it does not after a first save until it is synced, told
    // by the extension as `canHaveChildNote` tells it, rather than leave its notes behind.
    const oldDirectory = own !== undefined ? notePolicy.coverOf(own)
        : canHaveChildNote(path) ? stripExtension(path)
        : null;
    if (parent !== null && (
        parent === path
        || (oldDirectory !== null && parent.startsWith(`${oldDirectory}/`))
    )) {
        return { refusal: 'A note cannot be moved under itself or a note under it.' };
    }

    const moves: [string, string][] = [[path, newPath]];
    const newDirectory = oldDirectory === null ? null : stripExtension(newPath);
    // Its notes are the files in its directory, unless another note covers that too and is listed
    // first, which the tree then draws them under, as `buildPathForest` takes the first.
    const carries = oldDirectory !== null
        && entries.find((entry) => notePolicy.coverOf(entry) === oldDirectory) === own;
    if (carries && oldDirectory !== null && newDirectory !== null) {
        for (const entry of entries) {
            if (entry.path.startsWith(`${oldDirectory}/`)) {
                moves.push([entry.path, newDirectory + entry.path.slice(oldDirectory.length)]);
            }
        }
    }
    const refusal = refusalOfRenames(entries, moves);
    if (refusal !== null) {
        return { refusal };
    }
    if (newDirectory !== null) {
        // What is there already, less what the move takes away: a note moved up out of a directory
        // holding nothing but itself leaves it to the files it brings.
        const moving = new Set(moves.map(([from]) => from));
        if (entries.some((entry) => !moving.has(entry.path) && entry.path.startsWith(`${newDirectory}/`))) {
            return { refusal: `There is already a directory at ${newDirectory}.` };
        }
        // Nor to a directory another note covers already: the tree would draw them under whichever
        // of the two is listed first, which no reader chooses.
        const rival = moves.length > 1
            ? entries.find((entry) => notePolicy.coverOf(entry) === newDirectory)
            : undefined;
        if (rival !== undefined) {
            return { refusal: `${rival.path} already has ${newDirectory} for its notes.` };
        }
    }
    return { moves };
}

// Why moried would refuse one of `moves`, made one after another over `entries`, or `null` when it
// would make them all: as `path_taken` in `backend/src/main.rs`, a file at the path, files under
// it, or a file at a directory above it. A Git tree cannot hold a file and a directory of one name.
function refusalOfRenames(entries: readonly ListEntry2[], moves: readonly [string, string][]): string | null {
    const files = new Set(entries.map((entry) => entry.path));
    // How many of `files` each directory holds, at any depth.
    const held = new Map<string, number>();
    const count = (file: string, by: number): void => {
        for (const directory of directoriesAbove(file)) {
            held.set(directory, (held.get(directory) ?? 0) + by);
        }
    };
    files.forEach((file) => count(file, 1));
    for (const [from, to] of moves) {
        if (files.delete(from)) {
            count(from, -1);
        }
        if (files.has(to)) {
            return `There is already a file at ${to}.`;
        }
        if ((held.get(to) ?? 0) > 0) {
            return `There is already a directory at ${to}.`;
        }
        const above = directoriesAbove(to).find((directory) => files.has(directory));
        if (above !== undefined) {
            return `There is already a file at ${above}, where ${to} needs a directory.`;
        }
        files.add(to);
        count(to, 1);
    }
    return null;
}

// `a/b/c` -> `['a', 'a/b']`.
function directoriesAbove(path: string): string[] {
    const directories: string[] = [];
    for (let cut = path.indexOf('/'); cut !== -1; cut = path.indexOf('/', cut + 1)) {
        directories.push(path.slice(0, cut));
    }
    return directories;
}

// Newest first, mixing directories and files. Ties break on the path so that the tree cannot
// reorder itself between renders.
export function compareByLatestDesc(a: NoteNode, b: NoteNode): number {
    return compareInstantsDesc(a.latest, b.latest) || a.id.localeCompare(b.id);
}

// Give every node the newest time in its subtree.
//
// `flatten` is pre-order, in which a parent always precedes all of its descendants, so walking it
// backwards visits every child before its parent and one pass suffices.
function assignLatest(forest: Forest<NoteNode>): void {
    const preOrder = flatten(forest);
    for (let i = preOrder.length - 1; i >= 0; i -= 1) {
        const node = preOrder[i];
        if (node.parent === null) {
            continue;
        }
        const parent = forest.byId.get(node.parent);
        if (parent !== undefined && compareInstantsDesc(node.latest, parent.latest) < 0) {
            parent.latest = node.latest;
        }
    }
}

// `prefix` is the ground the tree stands on -- `''` for the whole repository, or a subtree.
export function buildNoteForest(
    entries: readonly ListEntry2[],
    prefix = '',
): Forest<NoteNode> {
    // Filtered here rather than rejected in `idOf`, which would warn once on every rebuild for
    // the couple of hundred entries the application stores under its own directories.
    const visible = entries.filter((entry) => !isHiddenPath(entry.path));
    const forest = buildPathForest(visible, prefix, notePolicy);
    assignLatest(forest);
    sortForest(forest, compareByLatestDesc);
    return forest;
}

// Where clicking this row should go, or `null` for a directory, which only opens.
export function noteRouteFor(node: NoteNode): RouteLocationRaw | null {
    if (node.entry === null) {
        return null;
    }
    return routeForMime(node.path, node.entry.mime_type);
}

export interface NoteBreadcrumb {
    title: string;
    to?: RouteLocationRaw;
}

export function noteBreadcrumbs(
    entries: readonly ListEntry2[],
    path: string,
    title: string,
): NoteBreadcrumb[] {
    const covering = new Map<string, ListEntry2>();
    for (const entry of entries) {
        const cover = notePolicy.coverOf(entry);
        if (cover !== null && !covering.has(cover)) {
            covering.set(cover, entry);
        }
    }

    // Walk the path rather than requiring a listed node: unsaved notes and files in the app's
    // hidden directories still have ancestors, even though the drawer does not show them.
    const segments = path.split('/');
    return segments.map((segment, index) => {
        if (index === segments.length - 1) {
            return { title };
        }
        const parent = covering.get(segments.slice(0, index + 1).join('/'));
        if (parent === undefined) {
            return { title: segment };
        }
        return {
            title: parent.title ?? nameOf(parent.path),
            to: routeForMime(parent.path, parent.mime_type),
        };
    });
}
