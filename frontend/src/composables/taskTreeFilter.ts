// The task tree as a search and a status filter leave it, and which of its branches are open: for
// a tree drawn below the search bar (TaskTreeSearch), which sets `search` and the statuses hidden.

import { type MaybeRefOrGetter, type Ref, computed, ref, toValue, watch } from 'vue';

import type { TaskTreeItem } from '@/task-forest';
import { branchIds, filterTaskTree, findsTasks, parseTaskQuery } from '@/task-tree-filter';

export function useTaskTreeFilter(
    items: MaybeRefOrGetter<TaskTreeItem[]>,
    hiddenStatuses: Ref<string[]>,
    // The branches open without a search, which the caller keeps as it likes.
    openNodes: Ref<string[]>,
    // The tags of the tasks above a task at the top of `items` that the tree does not draw, for a
    // tree listing tasks apart from those above them; see `TaskTreeFilter`.
    tagsAbove?: (item: TaskTreeItem) => readonly string[],
) {
    // What the tree is searched for: the search field's words once typing pauses.
    const search = ref('');

    const query = computed(() => parseTaskQuery(search.value));

    // The words to mark in the titles of the tasks found. A tag searched for marks nothing.
    const terms = computed<string[]>(() => query.value.words);

    // Whether a search is under way, for words or for tags. Tags only left out make none: the tree
    // keeps the branches open and closed as they were, less those left out, rather than open on
    // every task, each of them kept on its own account.
    const searching = computed<boolean>(() => findsTasks(query.value));

    const filtered = computed(() => filterTaskTree(toValue(items), { query: search.value, hiddenStatuses: hiddenStatuses.value, tagsAbove }));

    // The branches open while a search is under way, apart from `openNodes`, so clearing the search
    // leaves the tree as it was before it.
    const searchOpenNodes = ref<string[]>([]);

    // A search opens every branch it keeps, each being there for a task found under it. So does the
    // next search, and a change to the notes that changes which branches it keeps. Otherwise a branch
    // closed meanwhile stays closed, when a save only reorders the branches too.
    const searchBranches = computed<string[]>(() => searching.value ? branchIds(filtered.value.items) : []);
    watch(() => [search.value, ...[...searchBranches.value].sort()].join('\n'), () => {
        searchOpenNodes.value = searchBranches.value;
    });

    const open = computed<string[]>({
        get: () => searching.value ? searchOpenNodes.value : openNodes.value,
        set: (ids) => {
            if (searching.value) {
                searchOpenNodes.value = ids;
            }
            else {
                openNodes.value = ids;
            }
        },
    });

    // Opens the branches `ids` in the tree drawn without a search, and in the one drawn while a
    // search is under way, which opens and closes apart.
    function openAlso(ids: readonly string[]) {
        openNodes.value = [...new Set([...openNodes.value, ...ids])];
        if (searching.value) {
            searchOpenNodes.value = [...new Set([...searchOpenNodes.value, ...ids])];
        }
    }

    return { search, terms, searching, filtered, open, openAlso };
}
