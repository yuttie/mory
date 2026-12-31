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
import { declaringNoteOf } from '@/tables';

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
    // Filtered here rather than rejected in `idOf`, which would warn once on every rebuild for each
    // entry the application stores under its own directories.
    //
    // A table is one thing to its reader, in several files: its note stands for them all, and is as new
    // as the row last recorded.
    const files = new Map(entries.map((entry) => [entry.path, entry]));
    const recorded = new Map<string, string>();
    const listed = entries.filter((entry) => {
        if (isHiddenPath(entry.path)) {
            return false;
        }
        const note = declaringNoteOf(entry.path, (path) => files.get(path));
        if (note === undefined) {
            return true;
        }
        const latest = recorded.get(note.path);
        if (latest === undefined || compareInstantsDesc(entry.time, latest) < 0) {
            recorded.set(note.path, entry.time);
        }
        return false;
    });
    const visible = listed.map((entry): ListEntry2 => {
        const time = recorded.get(entry.path);
        return time !== undefined && compareInstantsDesc(time, entry.time) < 0 ? { ...entry, time } : entry;
    });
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
