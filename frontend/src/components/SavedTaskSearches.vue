<!-- The saved searches of the task tree, above it: each a row that lists what it finds when chosen,
     as a task's row lists its descendants, and opens to show them in the sidebar, each task found
     with what is under it and where it lives. -->
<template>
    <div
        v-if="entries.length > 0"
        class="saved-searches"
    >
        <section
            v-for="entry of entries"
            v-bind:key="entry.search.name"
            class="saved-search"
        >
            <v-list
                density="compact"
                class="py-0"
            >
                <v-list-item
                    v-bind:to="searchRouteFor(entry.search)"
                    v-bind:active="entry.search.name === selected"
                    v-bind:title="entry.search.name"
                    class="saved-search-row"
                    color="primary"
                >
                    <template #prepend>
                        <!-- Opens the search in the sidebar; the row itself chooses it. -->
                        <v-icon-btn
                            v-bind:icon="isOpen(entry.search.name) ? mdiChevronDown : mdiChevronRight"
                            variant="text"
                            size="small"
                            v-bind:title="isOpen(entry.search.name) ? `Hide what ${entry.search.name} finds` : `Show what ${entry.search.name} finds`"
                            v-bind:aria-expanded="isOpen(entry.search.name)"
                            v-on:click.stop.prevent="toggle(entry.search.name)"
                        />
                        <v-icon
                            v-bind:icon="mdiBookmarkOutline"
                            size="small"
                            class="mr-2"
                        />
                    </template>
                    <template #append>
                        <span
                            class="text-medium-emphasis saved-search-count"
                            v-bind:title="`${entry.forest.length} ${entry.forest.length === 1 ? 'task' : 'tasks'} found`"
                        >{{ entry.forest.length }}</span>
                        <slot
                            name="actions"
                            v-bind:search="entry.search"
                        />
                    </template>
                </v-list-item>
            </v-list>
            <div
                v-if="isOpen(entry.search.name)"
                class="saved-search-tasks"
            >
                <div
                    v-if="entry.forest.length === 0"
                    class="text-medium-emphasis text-body-2 px-4 py-2"
                >
                    No tasks found.
                </div>
                <TaskTree
                    v-else
                    v-bind:items="entry.forest"
                    v-bind:open="openNodes[entry.search.name] ?? []"
                    v-bind:active="active"
                    v-bind:route-for="taskRouteFor"
                    v-bind:caption-for="entry.captionFor"
                    fold-closed
                    show-add-child
                    show-edit
                    v-on:update:open="openNodes = { ...openNodes, [entry.search.name]: $event }"
                    v-on:add-child-task="$emit('add-child-task', $event)"
                    v-on:edit-task="$emit('edit-task', $event)"
                />
            </div>
        </section>
    </div>
</template>

<script lang="ts" setup>
import { mdiBookmarkOutline, mdiChevronDown, mdiChevronRight } from '@mdi/js';
import { computed, ref } from 'vue';
import type { RouteLocationRaw } from 'vue-router';

import TaskTree from '@/components/TaskTree.vue';
import { useLocalStorage } from '@/composables/localStorage';
import { type SavedSearch, savedSearchForest } from '@/saved-searches';
import { useTasksStore } from '@/stores/tasks';
import type { UUID } from '@/api';
import type { TaskNode, TaskTreeItem } from '@/task-forest';

const props = defineProps<{
    searches: readonly SavedSearch[];
    // The statuses the tree leaves out, which a search leaves out too.
    hiddenStatuses: readonly string[];
    // The name of the search chosen, if one is.
    selected?: string;
    // The task chosen, wherever it is listed.
    active?: UUID;
    searchRouteFor: (search: SavedSearch) => RouteLocationRaw;
    taskRouteFor: (task: TaskNode) => RouteLocationRaw;
}>();

defineEmits<{
    (e: 'add-child-task', value: UUID): void;
    (e: 'edit-task', value: UUID): void;
}>();

defineSlots<{
    // What can be done to a search, after the number of tasks it finds.
    actions(props: { search: SavedSearch }): unknown;
}>();

const tasks = useTasksStore();

// The searches open in the sidebar, by name, kept for the next visit as the tree's statuses are.
const opened = useLocalStorage<string[]>('task-saved-searches-open', []);

// The branches open in each search's tasks, by its name: the same task may be open in one and closed
// in another, or in the tree.
const openNodes = ref<Record<string, UUID[]>>({});

const entries = computed(() => props.searches.map((search) => {
    const forest = savedSearchForest(tasks.tree, search.query, props.hiddenStatuses);
    const listed = new Set(forest.map((item) => item.uuid));
    // Where each task found lives, as the tasks above it are not drawn above it here.
    const captionFor = (item: TaskTreeItem) => listed.has(item.uuid) ? captionOf(item.uuid) : undefined;
    return { search, forest, captionFor };
}));

function captionOf(id: UUID): string | undefined {
    const above = tasks.ancestorsOf(id).map((node) => node.title || 'Untitled');
    return above.length === 0 ? undefined : above.join(' › ');
}

function isOpen(name: string): boolean {
    return opened.value.includes(name);
}

function toggle(name: string) {
    opened.value = isOpen(name) ? opened.value.filter((each) => each !== name) : [...opened.value, name];
}

// Opens a search in the sidebar, as one just saved is, so what it finds is seen at once.
function open(name: string) {
    if (!isOpen(name)) {
        opened.value = [...opened.value, name];
    }
}

// Keeps a search open, or its branches, under the name it was given in place of the one it had.
function rename(from: string, to: string) {
    if (isOpen(from)) {
        opened.value = [...opened.value.filter((each) => each !== from && each !== to), to];
    }
    const { [from]: nodes, ...rest } = openNodes.value;
    openNodes.value = nodes === undefined ? rest : { ...rest, [to]: nodes };
}

// Forgets a search deleted, so one saved later under its name starts closed.
function forget(name: string) {
    opened.value = opened.value.filter((each) => each !== name);
    const { [name]: _, ...rest } = openNodes.value;
    openNodes.value = rest;
}

defineExpose({ open, rename, forget });
</script>

<style scoped>
.saved-search-count {
    font-size: 0.85em;
    margin-right: 4px;
}

/* Under the row of their search, so they read as its own. */
.saved-search-tasks {
    padding-left: 12px;
}
</style>
