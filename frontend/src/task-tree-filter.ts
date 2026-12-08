// Which rows the task tree draws under a search and a status filter: the tasks both let through,
// and every task above one, so a task found is still seen where it lives rather than torn from its
// parents.

import { tagsOf } from '@/tags';
import type { StatusKind } from '@/task';
import type { TaskTreeItem } from '@/task-forest';

export interface TaskTreeFilter {
    // What the search field holds, as `parseTaskQuery` reads it: words a task's title must each
    // hold, and tags one or another of its own must each hold, in any case and any order, and tags
    // none of the tasks from the top down to it may carry.
    query: string;
    // The statuses whose tasks are left out. A task naming no status is in the backlog, as its icon
    // and the Status view have it. One naming a status there is none of is never left out: no box
    // in the filter is its own, and a filter should not be what hides a task whose note is wrong.
    hiddenStatuses: readonly string[];
    // The tags of the tasks above a task at the top that the tree does not draw above it, as a saved
    // search lists a task it finds: a tag left out on one of them leaves the task out, as it would
    // leave it out of the whole tree. None when the top is the tree's own.
    tagsAbove?: (item: TaskTreeItem) => readonly string[];
}

// Statuses the filter shows or hides together, each in exactly one group, so that between them the
// groups can hide any task. The open ones are split by what keeps them from being worked on now:
// nothing (Actionable), something out of the reader's hands (Stalled), or the reader's own choice
// (Parked). The groups run from the tasks to work on now to those over with, rather than in the
// statuses' own order, which would put Backlog first and On hold sixth.
export const STATUS_PRESETS = [
    { title: 'Actionable', kinds: ['todo', 'in_progress'] },
    { title: 'Stalled', kinds: ['waiting', 'blocked'] },
    { title: 'Parked', kinds: ['backlog', 'on_hold'] },
    { title: 'Closed', kinds: ['done', 'canceled'] },
] as const satisfies readonly { title: string; kinds: readonly StatusKind[] }[];

export type PresetState = 'shown' | 'hidden' | 'mixed';

export function presetState(hidden: readonly string[], kinds: readonly string[]): PresetState {
    const shown = kinds.filter((kind) => !hidden.includes(kind)).length;
    if (shown === kinds.length) {
        return 'shown';
    }
    return shown === 0 ? 'hidden' : 'mixed';
}

// The hidden statuses with a group's shown, or hidden once all of them are shown already: a group
// partly shown is shown whole, as a box for a whole list ticks the list rather than clears it.
export function togglePreset(hidden: readonly string[], kinds: readonly string[]): string[] {
    if (presetState(hidden, kinds) === 'shown') {
        return [...hidden, ...kinds];
    }
    return hidden.filter((kind) => !kinds.includes(kind));
}

// A part of a title, and whether a search term covers it.
export interface TitleSegment {
    text: string;
    match: boolean;
}

// Split on any white space, the ideographic space included, so a query typed through an input
// method splits as one typed without.
//
// The terms and the titles are searched composed (NFC), as an input method types them: a title can
// be written with a letter and its mark apart, as in a name copied from a file on macOS, and its ガ
// would otherwise be no ガ that is typed.
export function searchTerms(query: string): string[] {
    return query.normalize('NFC').split(/\s+/u).filter((term) => term !== '');
}

// What a search asks of a task: words its title must each hold, tags one or another of its own must
// each hold, and tags that leave it out, with everything under it, when it or a task above it
// carries one.
export interface TaskQuery {
    // What a row marks in the titles it draws.
    words: string[];
    // Without their `#`.
    tags: string[];
    // Without their `-#`.
    excludedTags: string[];
}

const TAG_MARKS = ['#', '＃'];
// The minus an input method types while it composes Japanese, `ー`, and its full-width one, `－`,
// lead a tag left out as `-` does, for the reason the full-width `＃` asks for one.
const MINUSES = ['-', '－', 'ー'];

// A term starting with `#` asks for a tag, as it does in the Files view and in Quick add, and so
// does one starting with the full-width `＃` an input method types while it composes Japanese, where
// `#研究` would otherwise take a switch of mode to type. A `-` before it leaves the tag out instead,
// as a `-` before a term does in the notes' search. A `#` alone, or a `-` or a `-#`, asks for nothing
// yet: it is what is there while a tag is being typed, and would otherwise empty the list before its
// name. A `-` before a word is part of it, as the tags alone are left out.
export function parseTaskQuery(query: string): TaskQuery {
    const words: string[] = [];
    const tags: string[] = [];
    const excludedTags: string[] = [];
    for (const term of searchTerms(query)) {
        const minus = MINUSES.includes(term[0]);
        if (minus && TAG_MARKS.includes(term[1])) {
            if (term.length > 2) {
                excludedTags.push(term.slice(2));
            }
        }
        else if (TAG_MARKS.includes(term[0])) {
            if (term.length > 1) {
                tags.push(term.slice(1));
            }
        }
        else if (!(minus && term.length === 1)) {
            words.push(term);
        }
    }
    return { words, tags, excludedTags };
}

// Whether a query asks for nothing at all, and leaves nothing out.
export function isQueryEmpty(query: TaskQuery): boolean {
    return !findsTasks(query) && query.excludedTags.length === 0;
}

// Whether a query asks for tasks by what they hold, rather than only leaving some out: a tree
// searched for them opens on them, where one left with fewer branches is drawn as it was.
export function findsTasks(query: TaskQuery): boolean {
    return query.words.length > 0 || query.tags.length > 0;
}

// Case is ignored by the expression rather than by lowercasing both sides: a lowercased title can
// change length, and `highlight` marks positions in the title it draws.
function termPattern(term: string, flags: string): RegExp {
    return new RegExp(term.replace(/[.*+?^${}()|[\]\\]/gu, '\\$&'), `iu${flags}`);
}

function matcher(terms: readonly string[]): (title: string | null) => boolean {
    const patterns = terms.map((term) => termPattern(term, ''));
    return (title) => {
        const text = (title ?? '').normalize('NFC');
        return patterns.every((pattern) => pattern.test(text));
    };
}

export function titleMatches(title: string | null, terms: readonly string[]): boolean {
    return matcher(terms)(title);
}

// Each term in one title or another, as a row naming its task and the tasks above it is read
// whole: "report budget" finds the step "Budget" of the project "Report". A term is never found
// across two titles, as the row draws them apart.
export function titlesMatcher(terms: readonly string[]): (titles: readonly (string | null)[]) => boolean {
    const patterns = terms.map((term) => termPattern(term, ''));
    return (titles) => {
        const texts = titles.map((title) => (title ?? '').normalize('NFC'));
        return patterns.every((pattern) => texts.some((text) => pattern.test(text)));
    };
}

export function titlesMatch(titles: readonly (string | null)[], terms: readonly string[]): boolean {
    return titlesMatcher(terms)(titles);
}

// Each term in one tag or another, case aside, as a title holds a word: a part of a tag finds it,
// as the Files view finds one, so `#学生` finds the tasks tagged `学生:山仲` and `学生:松本` alike.
export function tagsMatcher(terms: readonly string[]): (tags: readonly string[]) => boolean {
    const patterns = terms.map((term) => termPattern(term, ''));
    return (tags) => {
        const texts = tags.map((tag) => tag.normalize('NFC'));
        return patterns.every((pattern) => texts.some((text) => pattern.test(text)));
    };
}

// Whether any term is in any tag, as a tag left out is found: an empty list of terms finds nothing,
// where `tagsMatcher` takes every tag list for none asked for.
export function anyTagMatcher(terms: readonly string[]): (tags: readonly string[]) => boolean {
    const patterns = terms.map((term) => termPattern(term, ''));
    return (tags) => {
        const texts = tags.map((tag) => tag.normalize('NFC'));
        return patterns.some((pattern) => texts.some((text) => pattern.test(text)));
    };
}

// Whether a task's own title and tags are what `query` asks for. Only its own: in a tree, the tasks
// above one are drawn above it, and a tag of theirs finds them rather than everything under them.
export function taskMatcher(query: TaskQuery): (task: Pick<TaskTreeItem, 'title' | 'metadata'>) => boolean {
    const titled = matcher(query.words);
    const tagged = tagsMatcher(query.tags);
    return (task) => titled(task.title) && tagged(tagsOf(task.metadata));
}

const graphemes = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

// The title, composed, cut where the terms start and end, every occurrence of each marked, overlaps
// merged. Composed, it looks as it did.
export function highlight(title: string, terms: readonly string[]): TitleSegment[] {
    const text = title.normalize('NFC');
    const marked = new Array<boolean>(text.length).fill(false);
    for (const term of terms) {
        // From each character on, not from the end of the last occurrence, so that both of the
        // overlapping ones in "Banana" are marked.
        const pattern = termPattern(term, 'g');
        for (let found = pattern.exec(text); found !== null; found = pattern.exec(text)) {
            marked.fill(true, found.index, found.index + found[0].length);
            pattern.lastIndex = found.index + String.fromCodePoint(text.codePointAt(found.index)!).length;
        }
    }
    // A mark ending inside what is drawn as one character, such as an emoji joined from several, is
    // widened to the whole of it: cut, it would be drawn as its parts.
    for (const { index, segment } of graphemes.segment(text)) {
        const end = index + segment.length;
        if (marked.slice(index, end).includes(true)) {
            marked.fill(true, index, end);
        }
    }
    const segments: TitleSegment[] = [];
    for (let index = 0; index < text.length; index++) {
        const last = segments.at(-1);
        if (last !== undefined && last.match === marked[index]) {
            last.text += text[index];
        }
        else {
            segments.push({ text: text[index], match: marked[index] });
        }
    }
    return segments;
}

// One set for every tree left whole, so a tree given it has nothing new to draw.
const NONE_FOUND: ReadonlySet<string> = new Set();

export interface FilteredTaskTree {
    items: TaskTreeItem[];
    // The tasks let through on their own account, rather than kept for those under them: the ones
    // both the search and the statuses shown let through. Empty when no status is hidden and nothing
    // is asked for, tags left out aside, as no task is then let through more than another.
    found: ReadonlySet<string>;
}

// A kept task whose subtasks are all left out is made a leaf, as v-treeview would otherwise give it
// a chevron that opens on nothing.
export function filterTaskTree(items: TaskTreeItem[], filter: TaskTreeFilter): FilteredTaskTree {
    const query = parseTaskQuery(filter.query);
    const hidden = new Set<unknown>(filter.hiddenStatuses);
    const left = withoutTagged(items, query.excludedTags, filter.tagsAbove);
    // The same array when nothing is filtered, so the tree has nothing new to draw. A tree with
    // branches left out and nothing asked for is the tree as it stands, with no task found in it more
    // than another, so none is drawn as kept only for what is under it.
    if (!findsTasks(query) && hidden.size === 0) {
        return { items: left, found: NONE_FOUND };
    }
    const found = new Set<string>();
    const matches = taskMatcher(query);
    function keep(item: TaskTreeItem): TaskTreeItem | null {
        const children = item.children?.map(keep).filter((child) => child !== null) ?? [];
        if (!hidden.has(item.metadata?.task?.status?.kind ?? 'backlog') && matches(item)) {
            found.add(item.uuid);
        }
        if (children.length > 0) {
            return { ...item, children };
        }
        if (!found.has(item.uuid)) {
            return null;
        }
        if (item.children === undefined) {
            return item;
        }
        const leaf = { ...item };
        delete leaf.children;
        return leaf;
    }
    return { items: left.map(keep).filter((item) => item !== null), found };
}

// The tree without each task carrying a tag among `terms`, and everything under it: a tag is mostly
// on a project or an area rather than on each of its steps, so what it leaves out is all of them.
// A task at the top is left out for a tag `tagsAbove` gives it as well. The same arrays wherever
// nothing is left out, so the rows there have nothing new to draw.
export function withoutTagged(
    items: TaskTreeItem[],
    terms: readonly string[],
    tagsAbove?: (item: TaskTreeItem) => readonly string[],
): TaskTreeItem[] {
    if (terms.length === 0) {
        return items;
    }
    const carries = anyTagMatcher(terms);
    function prune(list: TaskTreeItem[], above?: (item: TaskTreeItem) => readonly string[]): TaskTreeItem[] {
        const kept: TaskTreeItem[] = [];
        let changed = false;
        for (const item of list) {
            if (carries(tagsOf(item.metadata)) || (above !== undefined && carries(above(item)))) {
                changed = true;
                continue;
            }
            const children = item.children === undefined ? undefined : prune(item.children);
            if (children === item.children) {
                kept.push(item);
                continue;
            }
            changed = true;
            kept.push(withChildren(item, children!));
        }
        return changed ? kept : list;
    }
    return prune(items, tagsAbove);
}

// A task with none under it is a leaf, as v-treeview would otherwise give it a chevron that opens on
// nothing.
export function withChildren(item: TaskTreeItem, children: TaskTreeItem[]): TaskTreeItem {
    if (children.length > 0) {
        return { ...item, children };
    }
    const leaf = { ...item };
    delete leaf.children;
    return leaf;
}

// The rows holding others in a filtered tree: each is there for a task under it, and is opened to
// show it.
export function branchIds(items: readonly TaskTreeItem[]): string[] {
    return items.flatMap((item) => item.children === undefined ? [] : [item.uuid, ...branchIds(item.children)]);
}
