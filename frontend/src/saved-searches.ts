// The searches of the task tree saved under `saved_searches:` in `.mory/tasks.yaml`, each a view of
// the tasks the sidebar can list in place of the whole tree, listing the tasks it finds:
//
//     saved_searches:
//         - name: Projects under way
//           query: "#project"
//
// A query is what the tree's search field takes, words, `#tags` and `-#tags`. The web app alone
// reads them: what a search finds is a way of looking at the tasks, and changes nothing moried or
// the MCP tools work out, as `work_hours` changes nothing they do.

import YAML from 'yaml';

import { hasKey, sameValue, splice } from '@/frontmatter';
import { tagsOf } from '@/tags';
import type { TaskTreeItem } from '@/task-forest';
import { anyTagMatcher, filterTaskTree, findsTasks, isQueryEmpty, parseTaskQuery, taskMatcher, withChildren, withoutTagged } from '@/task-tree-filter';
import { type TasksYaml, isMapping, openTasksYaml, trimmedEnd, valueOf, wholeLines, writeBlock } from '@/tasks-yaml';

export interface SavedSearch {
    name: string;
    query: string;
}

const KEYS = new Set(['name', 'query']);

/// The saved searches a parsed `.mory/tasks.yaml` holds, and a problem for each value among them that
/// is not read: a search that is no mapping, has no name or no query, or is named as one before it
/// is, which is left out, and a key no search has, which is left alone. A file that is not a
/// mapping, or still holds the legacy task data, saves none, and says so through `readTaskSettings`
/// rather than twice.
export function readSavedSearches(value: unknown): { searches: SavedSearch[]; problems: string[] } {
    if (!isMapping(value) || 'tasks' in value) {
        return { searches: [], problems: [] };
    }
    const list = value.saved_searches;
    if (list === undefined || list === null) {
        return { searches: [], problems: [] };
    }
    if (!Array.isArray(list)) {
        return { searches: [], problems: ['saved_searches must be a list.'] };
    }
    const { listed, problems } = readList(list);
    return { searches: listed.map(({ search }) => search), problems };
}

// The searches listed from the items of `saved_searches:`, each with its place among them, which an
// edit of it needs, and a problem for each value not read.
function readList(list: readonly unknown[]): { listed: { search: SavedSearch; index: number }[]; problems: string[] } {
    const listed: { search: SavedSearch; index: number }[] = [];
    const problems: string[] = [];
    list.forEach((item, index) => {
        const which = `Saved search ${index + 1}`;
        if (!isMapping(item)) {
            problems.push(`${which} must be a mapping with a name and a query.`);
            return;
        }
        const { name, query } = item;
        if (typeof name !== 'string' || name.trim() === '') {
            problems.push(isAbsent(name) ? `${which} has no name; give it one.` : `${which} has a name that is not text; quote it.`);
            return;
        }
        const named = `Saved search "${name}"`;
        for (const key of Object.keys(item)) {
            if (!KEYS.has(key)) {
                problems.push(`${named} has ${key}, which nothing reads.`);
            }
        }
        if (typeof query !== 'string' || isQueryEmpty(parseTaskQuery(query))) {
            problems.push(isAbsent(query) ? `${named} has no query; give it words or #tags.` : `${named} has a query that is not text; quote it.`);
            return;
        }
        if (listed.some(({ search }) => search.name === name)) {
            problems.push(`${named} is named twice; only the first is listed.`);
            return;
        }
        listed.push({ search: { name, query }, index });
    });
    return { listed, problems };
}

// Whether a value that is to be text is missing, or text with nothing in it, rather than one YAML
// read as something else, as it reads `2026` or `true`: told apart, as the two are fixed apart.
function isAbsent(value: unknown): boolean {
    return value === undefined || value === null || typeof value === 'string';
}

export type SavedSearchEdit =
    | { kind: 'add'; search: SavedSearch }
    // The search named `name`, renamed or given another query, each kept where it was written.
    | { kind: 'update'; name: string; search: SavedSearch }
    | { kind: 'remove'; name: string };

/// `.mory/tasks.yaml` with `edit` made to its `saved_searches:`, every byte outside the block left
/// alone. A search is added after the last, changed where it is, keeping a comment beside it, or
/// removed with its lines; a block not written so that its searches can be found, as a flow list is
/// not, is written afresh, meaning the same but without the comments among them, and one left empty
/// goes. What the list holds that is not read -- a key no search has, a search with no name -- stays
/// as written.
///
/// Throws, writing nothing, on a file this cannot read or edit, on a name another search has, on a
/// search no longer there, or when the result would mean anything other than the original with
/// this edit.
export function writeSavedSearches(source: string, edit: SavedSearchEdit): string {
    const file = openTasksYaml(source);
    const before = file.value;
    const old = before.saved_searches;
    if (old !== undefined && old !== null && !Array.isArray(old)) {
        throw new Error('Its saved_searches: is not a list; fix it by hand first.');
    }
    const list: unknown[] = Array.isArray(old) ? [...old] : [];
    // A name is taken by any item holding it, listed or not, so the file never comes to hold two.
    const taken = (name: string) => list.some((item) => isMapping(item) && item.name === name);
    if (edit.kind !== 'remove' && edit.search.name.trim() === '') {
        throw new Error('A saved search needs a name.');
    }
    if (edit.kind !== 'remove' && isQueryEmpty(parseTaskQuery(edit.search.query))) {
        throw new Error('A saved search needs words or #tags to search for.');
    }
    // The search listed under the name, rather than the first item holding it: one before it that is
    // left out, for want of a query, would take the edit, and the search listed stay as it was.
    const index = edit.kind === 'add' ? -1 : readList(list).listed.find(({ search }) => search.name === edit.name)?.index ?? -1;
    if (edit.kind !== 'add' && index === -1) {
        throw new Error(`No search is saved as "${edit.name}" any more.`);
    }
    if (edit.kind !== 'remove' && (edit.kind === 'add' || edit.search.name !== edit.name) && taken(edit.search.name)) {
        throw new Error(`A search is saved as "${edit.search.name}" already.`);
    }
    if (edit.kind === 'add') {
        list.push({ ...edit.search });
    }
    else if (edit.kind === 'update') {
        list[index] = { ...(list[index] as Record<string, unknown>), ...edit.search };
    }
    else {
        list.splice(index, 1);
    }
    const expected = { ...before };
    delete expected.saved_searches;
    if (list.length > 0) {
        expected.saved_searches = list;
    }
    const means = (text: string) => sameValue(valueOf(YAML.parseDocument(text)), expected);
    const inPlace = editInPlace(file, edit, index);
    if (inPlace !== undefined && means(inPlace)) {
        return file.bom + inPlace;
    }
    const afresh = writeBlock(file, 'saved_searches', list.length > 0 ? list : undefined);
    if (!means(afresh)) {
        throw new Error('It is written in a way this cannot edit; change saved_searches: in it by hand.');
    }
    return file.bom + afresh;
}

// The edit made to the lines of the one search it is about, or `undefined` where the list is not
// written so that they can be found: no block yet, a flow list, a search to change that is not a
// block mapping, or an item that does not start on the line of its `-`. Removing the last search
// leaves the block to go whole, rather than leave the key with nothing under it.
function editInPlace(file: TasksYaml, edit: SavedSearchEdit, index: number): string | undefined {
    const { text, eol } = file;
    const block = file.root?.items.find((item) => hasKey(item, 'saved_searches'))?.value;
    if (!YAML.isSeq(block) || block.flow || block.items.length === 0) {
        return undefined;
    }
    const items = block.items as unknown[];
    if (!items.every((item) => YAML.isNode(item) && item.range)) {
        return undefined;
    }
    const nodes = items as YAML.Node[];
    if (edit.kind === 'add') {
        // Indented as the last item is, `-` and all.
        const last = nodes[nodes.length - 1];
        const lineStart = text.lastIndexOf('\n', last.range![0] - 1) + 1;
        const prefix = /^( *)-( +)$/u.exec(text.slice(lineStart, last.range![0]));
        if (prefix === null) {
            return undefined;
        }
        const column = prefix[0].length;
        const lines = prefix[0] + entry('name', edit.search.name) + eol
            + ' '.repeat(column) + entry('query', edit.search.query) + eol;
        const lineEnd = text.indexOf('\n', trimmedEnd(text, last.range![0], last.range![1]));
        return lineEnd === -1 ? text + eol + lines.slice(0, -eol.length) : splice(text, lineEnd + 1, lineEnd + 1, lines);
    }
    const node = nodes[index];
    if (edit.kind === 'remove') {
        if (nodes.length === 1) {
            return undefined;
        }
        const lines = wholeLines(text, node.range![0], trimmedEnd(text, node.range![0], node.range![1]));
        return splice(text, lines.from, lines.to, '');
    }
    if (!YAML.isMap(node) || node.flow) {
        return undefined;
    }
    const map = node;
    // Each value changed where it is written, from the end so the offsets before it stay put.
    const splices: { from: number; to: number; text: string }[] = [];
    for (const key of ['name', 'query'] as const) {
        const pair = map.items.find((item) => hasKey(item, key));
        if (pair === undefined || !YAML.isScalar(pair.value) || !pair.value.range) {
            return undefined;
        }
        if (pair.value.value !== edit.search[key]) {
            splices.push({ from: pair.value.range[0], to: pair.value.range[1], text: scalar(edit.search[key]) });
        }
    }
    return splices
        .sort((a, b) => b.from - a.from)
        .reduce((result, change) => splice(result, change.from, change.to, change.text), text);
}

// `key: value`, the value quoted where YAML needs it to be, as `"#project"` does.
function entry(key: string, value: string): string {
    return `${key}: ${scalar(value)}`;
}

function scalar(value: string): string {
    return YAML.stringify(value, { lineWidth: 0 }).trimEnd();
}

/// What a saved search lists: each task it finds, in the order the tree draws them, with what is
/// under it. A task found under another found is listed as its own, and left out from under that
/// one, so a search for the areas of work lists an area within another beside it rather than
/// hidden in it. The statuses hidden are left out as the tree leaves them out of all the tasks, the
/// tasks it lists at the top included: one of a hidden status is kept only for what is under it,
/// found or not, as a search is one view of the tasks as all of them are another. A tag left out
/// leaves out each task carrying it, and everything under it, before any is found; with nothing
/// else asked for, what is left is listed as the tree draws it, rather than every task found on
/// its own.
export function savedSearchForest(whole: readonly TaskTreeItem[], query: string, hiddenStatuses: readonly string[]): TaskTreeItem[] {
    const parsed = parseTaskQuery(query);
    if (isQueryEmpty(parsed)) {
        return [];
    }
    const tree = withoutTagged([...whole], parsed.excludedTags);
    if (!findsTasks(parsed)) {
        return filterTaskTree(tree, { query: '', hiddenStatuses }).items;
    }
    const matches = taskMatcher(parsed);
    const found: TaskTreeItem[] = [];
    function walk(items: readonly TaskTreeItem[]) {
        for (const item of items) {
            if (matches(item)) {
                found.push(item);
            }
            walk(item.children ?? []);
        }
    }
    walk(tree);
    const listed = new Set(found.map((item) => item.uuid));
    function without(item: TaskTreeItem): TaskTreeItem {
        if (item.children === undefined) {
            return item;
        }
        const children = item.children.filter((child) => !listed.has(child.uuid)).map(without);
        const same = children.length === item.children.length && children.every((child, index) => child === item.children![index]);
        return same ? item : withChildren(item, children);
    }
    return filterTaskTree(found.map(without), { query: '', hiddenStatuses }).items;
}

/// The tasks a saved search leaves out wherever they are: each carrying a tag it leaves out, and
/// everything under one. What is under a task it lists is listed less these, in the sidebar as
/// beside it.
export function savedSearchLeavesOut(tree: readonly TaskTreeItem[], query: string): ReadonlySet<string> {
    const left = new Set<string>();
    const terms = parseTaskQuery(query).excludedTags;
    if (terms.length === 0) {
        return left;
    }
    const carries = anyTagMatcher(terms);
    function walk(items: readonly TaskTreeItem[], out: boolean) {
        for (const item of items) {
            const itemOut = out || carries(tagsOf(item.metadata));
            if (itemOut) {
                left.add(item.uuid);
            }
            walk(item.children ?? [], itemOut);
        }
    }
    walk(tree, false);
    return left;
}
