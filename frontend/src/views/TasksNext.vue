<template>
    <div
        id="tasks-next"
        class="d-flex"
        v-bind:class="{ 'flex-column': !$vuetify.display.smAndUp, 'flex-row': $vuetify.display.smAndUp, phone: $vuetify.display.xs }"
    >
        <!-- Outside the check for a loaded store, so the app bar does not show the route's name
             until the tasks arrive. -->
        <AppBarContent>
            <v-toolbar-title class="ms-5">
                <div
                    v-if="store.isLoaded"
                    class="app-bar-title"
                >
                    <!-- First, so it stays put while the selection changes what follows it.
                         Opened by a tap as well as by hovering, since a phone cannot hover. -->
                    <v-menu
                        open-on-hover
                        open-on-click
                        location="bottom start"
                    >
                        <template v-slot:activator="{ props: statisticsProps }">
                            <span
                                v-bind="statisticsProps"
                                class="app-bar-count"
                            >
                                {{ tasksLeftText }}
                            </span>
                        </template>
                        <!-- Counted from the Status view's columns, so a task naming no status is
                             Backlog here as it is there. -->
                        <v-list>
                            <v-list-subheader>Statistics</v-list-subheader>
                            <v-list-item>
                                <v-list-item-title v-for="kind of STATUS_KINDS" v-bind:key="kind">
                                    {{ STATUS_LABEL[kind] }}: {{ taskStatuses[kind].length }}
                                </v-list-item-title>
                            </v-list-item>
                        </v-list>
                    </v-menu>
                    <v-divider
                        vertical
                        class="mx-3"
                    />
                    <template v-if="selectedNode">
                        <!-- Links, so a task up the path is one click away and can be opened in a
                             new tab. The root is what clears the selection: a row in the tree is a
                             link to its task, so clicking the selected one again keeps it. -->
                        <!-- From the view the sidebar lists the task in: a saved search starts the
                             path at the task it found the selected one under, as the sidebar
                             draws it. -->
                        <span class="app-bar-ancestors text-medium-emphasis">
                            <router-link
                                v-bind:to="routeInView(undefined)"
                                class="app-bar-link"
                            >
                                <v-icon
                                    v-if="treeViewName !== undefined"
                                    v-bind:icon="mdiBookmarkOutline"
                                    size="small"
                                />
                                {{ treeViewName ?? 'All tasks' }}
                            </router-link>
                            <template
                                v-for="node of selectedNodeAncestors"
                                v-bind:key="node.uuid"
                            >
                                <span class="app-bar-separator">›</span>
                                <!-- The view stays: going up lists the ancestor's descendants in
                                     the view they were listed in. -->
                                <router-link
                                    v-bind:to="routeInView(node.uuid)"
                                    class="app-bar-link"
                                >{{ node.title || 'Untitled' }}</router-link>
                            </template>
                        </span>
                        <span class="app-bar-separator text-medium-emphasis">›</span>
                        <span class="app-bar-current">{{ selectedNode.title || 'Untitled' }}</span>
                    </template>
                    <!-- A saved search lists what it finds in place of a task's descendants, as a view
                         beside all the tasks rather than under them. -->
                    <span
                        v-else-if="selectedSearchName !== undefined"
                        class="app-bar-current"
                    >
                        <v-icon
                            v-bind:icon="mdiBookmarkOutline"
                            size="small"
                        />
                        {{ selectedSearchName }}
                    </span>
                    <!-- The root alone, so the path still says what the list holds with nothing
                         selected, and the root does not come and go with the selection. -->
                    <span
                        v-else
                        class="app-bar-current"
                    >All tasks</span>
                </div>
            </v-toolbar-title>
        </AppBarContent>
        <template v-if="store.isLoaded">
            <!-- On a phone the tree and the list each take the whole screen, one at a time. The tree
                 is hidden rather than taken out while the list is shown, so going back to it finds
                 it scrolled where it was left. -->
            <v-sheet
                v-show="treeShown"
                ref="treeContainerRef"
                class="task-tree-container"
            ><!-- NOTE: Necessary for <TaskTree> to have vertical scrollbar -->
                <!-- The tasks the sidebar lists, one way of looking at them at a time: all of them,
                     or what a saved search finds. Choosing one lists the same in the view beside
                     it, as choosing a task lists what is under it. -->
                <div class="tree-view-picker d-flex align-center flex-grow-0">
                    <v-select
                        v-bind:model-value="treeViewKey"
                        v-bind:items="treeViewItems"
                        label="View"
                        density="compact"
                        variant="outlined"
                        hide-details
                        v-on:update:model-value="onTreeViewChosen"
                    >
                        <template #selection="{ item }">
                            <v-icon
                                v-bind:icon="item.icon"
                                size="small"
                                class="mr-2"
                            />
                            <span class="text-truncate">{{ item.title }}</span>
                        </template>
                        <template #item="{ props: itemProps, item }">
                            <v-list-item
                                v-bind="itemProps"
                                v-bind:prepend-icon="item.icon"
                            >
                                <template
                                    v-if="item.count !== undefined"
                                    #append
                                >
                                    <span
                                        class="text-medium-emphasis tree-view-count"
                                        v-bind:title="countTitle(item.count, item.finds)"
                                    >{{ item.count }}</span>
                                </template>
                            </v-list-item>
                        </template>
                    </v-select>
                    <v-icon-btn
                        v-if="treeViewSearch !== undefined"
                        v-bind:icon="mdiPencilOutline"
                        class="ml-1"
                        v-bind:title="`Edit ${treeViewSearch.name}`"
                        v-bind:aria-label="`Edit ${treeViewSearch.name}`"
                        v-on:click="onEditSearch(treeViewSearch)"
                    />
                </div>
                <TaskTreeSearch
                    v-model:search="treeSearch"
                    v-model:hidden-statuses="hiddenTreeStatuses"
                    class="tree-search flex-grow-0"
                    savable
                    v-on:save="onSaveSearch"
                />
                <template v-if="treeViewName !== undefined && treeViewForest.length === 0">
                    <div
                        v-if="treeViewEmptyText !== undefined"
                        class="text-medium-emphasis pa-4"
                    >
                        {{ treeViewEmptyText }}
                    </div>
                </template>
                <div
                    v-else-if="filteredForest.length === 0 && store.tree.length > 0"
                    class="text-medium-emphasis pa-4"
                >
                    No tasks match.
                </div>
                <!-- Each task a saved search finds says where it lives, as the tasks above it are not
                     drawn above it here. A task dropped on another goes under that one wherever
                     either is listed: a drop names only the new parent, which is the row's task in
                     any view. -->
                <TaskTree
                    ref="taskTreeRef"
                    v-bind:items="filteredForest"
                    v-bind:active="activeNodeId"
                    v-bind:route-for="treeRouteFor"
                    v-bind:open="treeOpenNodes"
                    v-bind:highlight="treeTerms"
                    v-bind:found="filteredTree.found"
                    v-bind:fold-closed="!treeSearching"
                    v-bind:caption-for="treeViewName === undefined ? undefined : captionInView"
                    show-add-child
                    show-edit
                    movable
                    v-on:update:open="treeOpenNodes = $event"
                    v-on:add-child-task="onAddChildTask"
                    v-on:edit-task="onEditTask"
                    v-on:move="onTaskMove"
                    style="flex: 1 1 0"
                />
            </v-sheet>
            <div class="item-view d-flex flex-column">
                <v-toolbar ref="toolbarRef" flat border color="transparent" class="item-toolbar flex-grow-0">
                    <!-- View mode selector -->
                    <v-btn-toggle
                        v-bind:model-value="chosenViewMode"
                        v-on:update:model-value="onViewModeChange"
                        mandatory
                        class="ml-2"
                    >
                        <v-btn
                            v-for="{ text, icon, value } of viewModeOptions"
                            v-bind:key="value"
                            v-bind:value="value"
                            v-bind:title="text"
                            class="toolbar-button"
                        >
                            <v-icon>{{ icon }}</v-icon>
                            <span class="toolbar-label">{{ text }}</span>
                        </v-btn>
                    </v-btn-toggle>
                    <!-- The selected task, in its editor over its list. A link, matched with its
                         query as a task in the list is, or it would be the current page on the
                         list itself; never drawn as current even so, as the dialog it opens covers
                         it. All tasks is no task to edit, and the button stays in its place for it,
                         so the buttons after it do not move with the selection. -->
                    <v-btn
                        title="Edit"
                        color="primary"
                        variant="outlined"
                        class="toolbar-button ml-3"
                        v-bind:to="activeNodeId === undefined ? undefined : taskRoute(activeNodeId, addressedViewMode, treeViewName)"
                        exact
                        v-bind:disabled="activeNodeId === undefined"
                        v-bind:active="false"
                    >
                        <v-icon>{{ mdiPencil }}</v-icon>
                        <span class="toolbar-label">Edit</span>
                    </v-btn>
                    <!-- Under the selected task, or at the top with all the tasks listed, or a
                         search only leaving tags out, whose top is the tree's. -->
                    <v-btn
                        title="Add"
                        color="primary"
                        variant="outlined"
                        class="toolbar-button ml-2"
                        v-bind:disabled="nowhereToAdd"
                        v-on:click="newTask"
                    >
                        <v-icon>{{ mdiPlus }}</v-icon>
                        <span class="toolbar-label">Add</span>
                    </v-btn>
                    <!-- Under the selected task, as Add puts one. A phone has no room for it
                         beside the view modes, nor has a toolbar squeezed between the drawer and
                         the tree, so there it is in the menu. -->
                    <v-btn
                        v-if="!quickAddInMenu"
                        title="Quick add"
                        color="primary"
                        variant="outlined"
                        class="toolbar-button ml-2"
                        v-bind:disabled="nowhereToAdd"
                        v-on:click="openQuickAdd"
                    >
                        <v-icon>{{ mdiFormatListChecks }}</v-icon>
                        <span class="toolbar-label">Quick add</span>
                    </v-btn>
                    <v-spacer />
                    <v-menu
                        v-model="itemViewMenuIsVisible"
                        v-bind:close-on-content-click="false"
                    >
                        <template v-slot:activator="{ props: menuProps }">
                            <v-icon-btn
                                v-bind:icon="mdiDotsVertical"
                                v-bind="menuProps"
                                class="mr-2"
                            ></v-icon-btn>
                        </template>
                        <v-list>
                            <v-list-item
                                v-if="quickAddInMenu"
                                v-bind:prepend-icon="mdiFormatListChecks"
                                title="Quick add"
                                v-bind:disabled="nowhereToAdd"
                                v-on:click="openQuickAdd"
                            ></v-list-item>
                            <v-list-subheader>Config</v-list-subheader>
                            <v-list-item title="Hide completed tasks in item view">
                                <template v-slot:prepend>
                                    <v-switch
                                        v-model="hideCompletedInItemView"
                                        hide-details
                                        class="mt-0 mr-2"
                                    ></v-switch>
                                </template>
                            </v-list-item>
                        </v-list>
                    </v-menu>
                </v-toolbar>
                <v-alert
                    v-if="planHistoryError"
                    type="warning"
                    class="item-alert"
                >
                    {{ planHistoryError }}
                </v-alert>
                <v-alert
                    v-for="problem of taskSettings.problems"
                    v-bind:key="problem"
                    type="warning"
                    class="item-alert"
                >
                    {{ problem }}
                </v-alert>
                <!-- Hidden while a phone shows the tree in its place, as the tree is while the list
                     is shown, rather than taken out: a task chosen in the tree next is listed in the
                     view as it was left, at the week it was moved to and with a task half typed in
                     it, as it is beside the tree, and without reading the plans again. -->
                <div
                    v-show="listShown"
                    class="view-container flex-grow-1"
                >
                    <!-- Plan view -->
                    <TaskPlanView
                        v-if="descendantsViewMode === 'plan'"
                        v-bind:candidates="filteredSelectedNodeDescendants"
                        v-bind:route-for="listRouteFor"
                        v-bind:list-root="activeNodeId"
                        v-bind:nowhere-to-add="nowhereToAdd"
                    />
                    <!-- Schedule view -->
                    <TaskScheduleView
                        v-else-if="descendantsViewMode === 'schedule'"
                        v-bind:candidates="filteredSelectedNodeDescendants"
                        v-bind:route-for="listRouteFor"
                        v-bind:list-root="activeNodeId"
                    />
                    <!-- Status view -->
                    <TaskStatusView
                        v-else-if="descendantsViewMode === 'status'"
                        v-bind:task-statuses="taskStatuses"
                        v-bind:known-contacts="store.knownContacts"
                        v-bind:route-for="listRouteFor"
                        v-bind:list-root="activeNodeId"
                        v-on:status-change="onTaskStatusChange"
                    />
                    <!-- Eisenhower Matrix view -->
                    <TaskEisenhowerView
                        v-else-if="descendantsViewMode === 'eisenhower'"
                        v-bind:eisenhower-quadrants="eisenhowerQuadrants"
                        v-bind:route-for="listRouteFor"
                        v-bind:list-root="activeNodeId"
                    />
                </div>
            </div>
        </template>
        <!-- Drawn by the view rather than as a v-overlay: Vuetify puts an overlay opened over another
             just above it, so a dialog or a menu opened while the tasks loaded came out under the
             app bar and the drawer, which this stays beneath to leave them usable. -->
        <v-fade-transition>
            <div
                v-if="store.isLoading"
                class="loading d-flex align-center justify-center"
            >
                <v-progress-circular indeterminate size="64" />
            </div>
        </v-fade-transition>
        <v-snackbar v-model="error" color="error" location="top" timeout="5000">{{ error }}</v-snackbar>

        <!-- The task the address names, in its editor over the list, which stays as it was. A save
             leaves it open for the next change, or closes it as asked. Closes like any dialog while
             nothing is unsaved; from then on only its own buttons do, and `keepUnsavedEdit` refuses
             Back, so a stray click, Escape or Back cannot throw an edit away. Back changes the
             address, which closes it by itself: Vuetify's own handling of Back would cancel that
             and close it a second time. -->
        <v-dialog
            ref="editorDialogRef"
            v-bind:model-value="editedNode !== undefined"
            v-bind:fullscreen="$vuetify.display.smAndDown"
            v-bind:persistent="taskEditorRef?.isModified ?? false"
            v-bind:close-on-back="false"
            max-width="1400"
            height="100%"
            v-on:update:model-value="closeEditor"
            v-on:after-leave="returnFocus"
        >
            <v-progress-linear
                v-bind:active="writing"
                indeterminate
                absolute
                color="primary"
                style="z-index: 1;"
            />
            <TaskEditorNext
                ref="taskEditorRef"
                v-bind:task-path="editedPath"
                v-bind:known-tags="store.knownTags"
                v-bind:known-contacts="store.knownContacts"
                v-bind:writing="writing"
                v-bind:leaving="leaving"
                v-on:save="onEditedTaskSave"
                v-on:delete="onEditedTaskDelete"
                v-on:cancel="closeEditor"
                v-on:change-parent="showChangeParentDialog"
                v-on:add-subtask="onAddSubtask"
                v-on:quick-add="onQuickAddSubtasks"
            />
        </v-dialog>
        <NewTaskDialog
            ref="newTaskDialogRef"
            v-model="newTaskDialogIsVisible"
            v-bind:initial-parent="newTaskStart"
        />
        <QuickAddTasksDialog
            v-model="quickAddDialogIsVisible"
            v-bind:initial-parent="quickAddStart"
        />
        <SavedSearchDialog
            v-model="searchDialogIsVisible"
            v-bind:editing="searchEdited"
            v-bind:initial-query="searchToSave"
            v-on:saved="onSearchSaved"
            v-on:removed="onSearchRemoved"
        />

        <!-- Parent Selection Dialog -->
        <ParentSelectionDialog
            v-model="showParentDialog"
            mode="move"
            v-bind:parent="editedNode?.parent ?? null"
            v-bind:exclude="editedNode?.uuid"
            v-bind:task-title="editedNode?.title || 'Untitled'"
            v-bind:items="store.tree"
            v-on:choose="onParentChosen"
        />
    </div>
</template>

<script lang="ts" setup>
import { readImportance, isUrgent, compareUrgency, taskInstant } from '@/urgency';
import { useTaskSettingsStore } from '@/stores/taskSettings';
import { ref, reactive, computed, watch, nextTick, onMounted, onUnmounted, type ComponentPublicInstance } from 'vue';
import { usePlansStore } from '@/stores/plans';
import {
    type RouteLocationNormalized,
    type RouteLocationRaw,
    onBeforeRouteLeave,
    onBeforeRouteUpdate,
    useRoute,
    useRouter,
} from 'vue-router';
import type { VDialog } from 'vuetify/components';
import { useDisplay } from 'vuetify';
import { useFailureNotice } from '@/composables/failureNotice';
import { useLocalStorage } from '@/composables/localStorage';
import AppBarContent from '@/components/AppBarContent.vue';
import TaskTreeSearch from '@/components/TaskTreeSearch.vue';
import SavedSearchDialog from '@/components/SavedSearchDialog.vue';
import { type SavedSearch, savedSearchForest, savedSearchLeavesOut } from '@/saved-searches';
import { findsTasks, parseTaskQuery } from '@/task-tree-filter';
import { tagsOf } from '@/tags';
import { useTaskTreeFilter } from '@/composables/taskTreeFilter';
import type NewTaskDialog from '@/components/NewTaskDialog.vue';
import type TaskTree from '@/components/TaskTree.vue';

import {
    mdiBookmarkOutline,
    mdiCalendarClockOutline,
    mdiCalendarMultiselectOutline,
    mdiDotsVertical,
    mdiFileTreeOutline,
    mdiFormatListChecks,
    mdiPencilOutline,
    mdiGridLarge,
    mdiPencil,
    mdiPlus,
    mdiTrafficLightOutline,
} from '@mdi/js';

import { type TaskNode, type TaskTreeItem } from '@/task-forest';
import {
    type ListViewMode,
    type ViewMode,
    LAST_LIST_VIEW_MODE_KEY,
    LAST_VIEW_MODE_KEY,
    TREE_VIEW_MODE,
    isListViewMode,
    isTasksRoute,
    taskRoute,
    tasksRoute,
    treeViewOf,
    viewModeOf,
    withTreeView,
} from '@/task-route';
import { SavedUnlisted, useTasksStore } from '@/stores/tasks';
import { useZoneStore } from '@/stores/zone';
import type { TaskWritten } from '@/api';

import { type UUID, type Status, type StatusKind, type Task, STATUS_KINDS, STATUS_LABEL, draftText } from '@/task';
import axios from 'axios';

// Stores
const store = useTasksStore();
const zones = useZoneStore();
const taskSettings = useTaskSettingsStore();
const planHistoryError = ref('');
void taskSettings.load();

// Router
const router = useRouter();
const route = useRoute();

const display = useDisplay();

// Emits
const emit = defineEmits<{
    (e: 'tokenExpired', callback: () => void): void;
}>();

// Reactive states
const taskEditorRef = ref<any>(null);
const editorDialogRef = ref<InstanceType<typeof VDialog> | null>(null);
const newTaskDialogRef = ref<InstanceType<typeof NewTaskDialog> | null>(null);
const taskTreeRef = ref<InstanceType<typeof TaskTree> | null>(null);
const newTaskDialogIsVisible = ref(false);
// The task the next new task starts under, or `null` for the top: from Add, the selected task;
// from a row's own button, that row's task.
const newTaskStart = ref<UUID | null>(null);
const error = ref<string | null>(null);
const { tellFailure } = useFailureNotice((message) => {
    error.value = message;
});
// The statuses the tree leaves out, by name rather than by those it shows, so a status added
// later is shown until it is unticked.
const hiddenTreeStatuses = useLocalStorage<string[]>('task-tree-hidden-statuses', hiddenBySwitch());
const hideCompletedInItemView = useLocalStorage('hide-completed-in-item-view', false);
const showParentDialog = ref<boolean>(false);
// The tasks being saved from the editor, by UUID. A save waits for the listing to show it and the
// editor to read it again, and a second press meanwhile would write the task again.
const saving = reactive(new Set<UUID>());
// The tasks being moved from the editor, by UUID, until the listing shows each where it went. A save
// meanwhile would write the task, or one under it, back to the path it left.
const moving = reactive(new Set<UUID>());
// The tasks being deleted from the editor, by UUID, until the listing shows each gone. A save, a move
// or another deletion meanwhile would be refused as of a task gone elsewhere.
const deleting = reactive(new Set<UUID>());
const quickAddDialogIsVisible = ref(false);
// Where the next outline starts, as `newTaskStart` for a single task: from Quick add, under the
// selected task; from the editor, under the task it holds.
const quickAddStart = ref<UUID | null>(null);
const itemViewMenuIsVisible = ref(false);
// Statuses dropped in the status view and still being written, by task. The task is drawn where it
// was dropped until the listing shows the write, rather than jumping back to its old column.
const droppedStatuses = reactive(new Map<UUID, StatusKind>());

// URL-derived state (single source of truth)
const selectedNode = computed<TaskNode | undefined>(() => {
    if (isTasksRoute(route) && route.params.selectedNodeId) {
        const nodeId = route.params.selectedNodeId === '_' ? undefined : route.params.selectedNodeId as string;
        return nodeId ? store.node(nodeId) : undefined;
    }
    return undefined;
});

// The saved search the address names for the sidebar to list, by its name, or none for all the
// tasks.
const addressedTreeView = computed<string | undefined>(() => {
    return treeViewOf(route);
});

// The task the address chooses, for the addresses that keep the list as it is.
const selection = computed<string | undefined>(() => selectedNode.value?.uuid);

// What each saved search lists, by its name, leaving out the statuses the tree hides, and the tasks
// it leaves out wherever they are, which are not under any it finds either. A search not saved, or
// not read yet, lists nothing.
const searchForests = computed(() => new Map(taskSettings.savedSearches.map((search) => {
    return [search.name, savedSearchForest(store.tree, search.query, hiddenTreeStatuses.value)];
})));
const searchLeavesOut = computed(() => new Map(taskSettings.savedSearches.map((search) => {
    return [search.name, savedSearchLeavesOut(store.tree, search.query)];
})));

// Whether the saved search `name` leaves the task `id` out, by a tag on it or on a task above it.
function leftOutBy(name: string, id: UUID): boolean {
    return searchLeavesOut.value.get(name)?.has(id) ?? false;
}

// What each saved search holds, by its name: what it lists, and what it leaves out only for the
// statuses the tree hides. A task chosen in it stays chosen there once its status is hidden, as
// when it is finished, as one does among all the tasks.
const searchHoldings = computed(() => new Map(taskSettings.savedSearches.map((search) => {
    return [search.name, savedSearchForest(store.tree, search.query, [])];
})));

// The tasks above `id` that a forest draws above it: those from the task it lists `id` under, or
// none when it lists `id` itself at the top. Undefined when it lists `id` nowhere.
function ancestorsWithin(forest: readonly TaskTreeItem[], id: UUID): TaskNode[] | undefined {
    const roots = new Set(forest.map((item) => item.uuid));
    if (roots.has(id)) {
        return [];
    }
    const above = store.ancestorsOf(id);
    for (let index = above.length - 1; index >= 0; index -= 1) {
        if (roots.has(above[index].uuid)) {
            return above.slice(index);
        }
    }
    return undefined;
}

// The saved search whose tasks the sidebar lists, by name, or none while it lists all of them: the
// one the address names, so the sidebar and the list beside it hold the same, a task chosen in it
// keeps it there, and a bookmark, a new tab or Back gives it back. A task it does not hold is shown
// among all the tasks, as one a link names it with after the task has left it, once the searches
// are read: until then none holds anything.
const treeViewName = computed<string | undefined>(() => {
    const name = addressedTreeView.value;
    const node = selectedNode.value;
    if (name === undefined || node === undefined || taskSettings.readAt === null) {
        return name;
    }
    const forest = searchHoldings.value.get(name);
    return forest !== undefined && !leftOutBy(name, node.uuid) && ancestorsWithin(forest, node.uuid) !== undefined ? name : undefined;
});

// The saved search chosen with no task chosen in it, whose tasks the list beside the sidebar lists
// in place of a task's descendants.
const selectedSearchName = computed<string | undefined>(() => {
    return selectedNode.value === undefined ? treeViewName.value : undefined;
});

// The address names no search that does not hold the task chosen, so that it says what is drawn: a
// bookmark taken then is of all the tasks, and choosing a task the search lists next does not bring
// it back.
watch(() => addressedTreeView.value !== undefined && treeViewName.value === undefined, (left) => {
    if (left) {
        void router.replace(withTreeView(route, undefined));
    }
}, { immediate: true });

// The key a view goes by in the picker and among the branches open in each: `_` for all the tasks,
// and a saved search's name after a prefix, as a search may be named `_` too.
const SEARCH_KEY_PREFIX = 'search:';

function viewKeyOf(name: string | undefined): string {
    return name === undefined ? '_' : SEARCH_KEY_PREFIX + name;
}

function viewNameOfKey(key: string): string | undefined {
    return key.startsWith(SEARCH_KEY_PREFIX) ? key.slice(SEARCH_KEY_PREFIX.length) : undefined;
}

const treeViewSearch = computed<SavedSearch | undefined>(() => {
    return taskSettings.savedSearches.find((search) => search.name === treeViewName.value);
});

// The view as the picker names it.
const treeViewKey = computed<string>(() => viewKeyOf(treeViewName.value));

// The tasks the sidebar lists, before its own search field and status filter.
const treeViewForest = computed<TaskTreeItem[]>(() => {
    return treeViewName.value === undefined ? store.tree : searchForests.value.get(treeViewName.value) ?? [];
});

// The tasks the sidebar's view holds, those of the statuses hidden included, for where the path to
// a task chosen in it starts and what is opened to draw it.
const treeViewHolding = computed<TaskTreeItem[]>(() => {
    return treeViewName.value === undefined ? store.tree : searchHoldings.value.get(treeViewName.value) ?? [];
});

// The views the picker offers: all the tasks, then each saved search with how many tasks it finds,
// and one the address names that is not saved, as before the searches are read, so it is still
// named, with no count, as nothing says what it would find.
const treeViewItems = computed(() => {
    const items: { title: string; value: string; icon: string; count?: number; finds?: boolean }[] = [
        { title: 'All tasks', value: '_', icon: mdiFileTreeOutline },
        ...taskSettings.savedSearches.map((search) => {
            const forest = searchForests.value.get(search.name) ?? [];
            const finds = findsTasks(parseTaskQuery(search.query));
            return {
                title: search.name,
                value: viewKeyOf(search.name),
                icon: mdiBookmarkOutline,
                count: finds ? foundAtTop(forest) : forest.length,
                finds,
            };
        }),
    ];
    if (treeViewName.value !== undefined && treeViewSearch.value === undefined) {
        items.push({ title: treeViewName.value, value: treeViewKey.value, icon: mdiBookmarkOutline });
    }
    return items;
});

// How many tasks a search finds, of those it lists at the top: not one of a status hidden, which it
// keeps only for what is under it, drawn dimmed, as the tree keeps one among all the tasks.
function foundAtTop(forest: readonly TaskTreeItem[]): number {
    const hidden = new Set<unknown>(hiddenTreeStatuses.value);
    return forest.filter((item) => !hidden.has(item.metadata?.task?.status?.kind ?? 'backlog')).length;
}

// Why a saved search chosen lists no task: it finds none, or none is saved under its name, as when
// it was renamed or deleted elsewhere. Nothing until the searches are read, as until then every
// search would seem to find nothing.
const treeViewEmptyText = computed<string | undefined>(() => {
    if (treeViewSearch.value !== undefined) {
        return 'No tasks found.';
    }
    return taskSettings.readAt === null ? undefined : `No search is saved as “${treeViewName.value}”.`;
});

// What the count beside a view in the picker counts: the tasks its search finds, or for a search
// only leaving tags out, which finds none, the tasks at the top of the tree it leaves.
function countTitle(count: number, finds: boolean | undefined): string {
    return `${count} ${count === 1 ? 'task' : 'tasks'} ${finds === false ? 'at the top' : 'found'}`;
}

const treeViewRoots = computed(() => new Set(treeViewForest.value.map((item) => item.uuid)));

// Where each task a saved search finds lives, as the tasks above it are not drawn above it there.
function captionInView(item: TaskNode): string | undefined {
    if (!treeViewRoots.value.has(item.uuid)) {
        return undefined;
    }
    const above = store.ancestorsOf(item.uuid).map((node) => node.title || 'Untitled');
    return above.length === 0 ? undefined : above.join(' › ');
}

// The branches open in each view's tree while no search is under way, by the view's key: the same
// task may be open in one and closed in another.
const openNodesByView = ref<Record<string, UUID[]>>({});
const openNodes = computed<UUID[]>({
    get: () => openNodesByView.value[treeViewKey.value] ?? [],
    set: (ids) => {
        openNodesByView.value = { ...openNodesByView.value, [treeViewKey.value]: ids };
    },
});

// The toolbar's own width, which the window's does not tell: beside the drawer and the tree, a
// window 840px wide leaves it 274px, where its buttons without their labels take 300px.
const treeContainerRef = ref<ComponentPublicInstance | null>(null);
const toolbarRef = ref<ComponentPublicInstance | null>(null);
const toolbarWidth = ref(Infinity);
const toolbarObserver = new ResizeObserver(([entry]) => { toolbarWidth.value = entry.contentRect.width; });
watch(toolbarRef, (toolbar) => {
    toolbarObserver.disconnect();
    if (toolbar) {
        toolbarObserver.observe(toolbar.$el as Element);
    }
});
onUnmounted(() => toolbarObserver.disconnect());
const quickAddInMenu = computed(() => display.xs.value || toolbarWidth.value < 310);

// The view mode the address names: one of the list's, or the tree, which a phone shows in place of
// the list. The addresses that keep the view as it is carry this one on.
const addressedViewMode = computed<ViewMode>(() => {
    return isTasksRoute(route) ? viewModeOf(route) : 'plan';
});

// The mode the list was last in, which it is in again while the address names the tree: where
// choosing a task in the tree goes on a phone, and what a wider window draws beside the tree.
const lastListViewMode = useLocalStorage<ListViewMode>(LAST_LIST_VIEW_MODE_KEY, 'plan');

const descendantsViewMode = computed<ListViewMode>(() => {
    if (addressedViewMode.value !== TREE_VIEW_MODE) {
        return addressedViewMode.value;
    }
    return isListViewMode(lastListViewMode.value) ? lastListViewMode.value : 'plan';
});

// A phone opens the tasks in the mode it last showed them in, so only a phone records one.
watch(addressedViewMode, (mode) => {
    if (mode !== TREE_VIEW_MODE) {
        lastListViewMode.value = mode;
    }
    if (display.xs.value) {
        localStorage.setItem(LAST_VIEW_MODE_KEY, JSON.stringify(mode));
    }
}, { immediate: true });

// Which of the two a phone shows; a wider window has room for both.
const listShown = computed(() => !display.xs.value || addressedViewMode.value !== TREE_VIEW_MODE);
const treeShown = computed(() => !display.xs.value || addressedViewMode.value === TREE_VIEW_MODE);

// The mode drawn as chosen among the buttons: on a phone the tree is one of them.
const chosenViewMode = computed<ViewMode>(() => display.xs.value ? addressedViewMode.value : descendantsViewMode.value);

// The task chosen is brought into sight as the tree is shown again: it may have changed from the path
// above the list, and a phone that opened a task's list from its address never saw the tree at all.
// Where the tree was scrolled is the browser's to keep while it is hidden.
watch(treeShown, async (shown) => {
    if (!shown || !display.xs.value) {
        return;
    }
    await nextTick();
    const container = treeContainerRef.value?.$el as Element | undefined;
    container?.querySelector('.v-list-item--active')?.scrollIntoView({ block: 'nearest' });
});

// The task open in the editor over the list, which the address names. A task the listing does not
// hold has no path to read it from: not yet, while the first listing is on its way, and the editor
// opens once it lands.
const editedNode = computed<TaskNode | undefined>(() => {
    const id = route.query.task;
    return typeof id === 'string' ? store.node(id) : undefined;
});

// Whether the task in the editor is leaving the path it is at: being deleted, or being moved, by
// itself or with a task above it. What would be started under it is held back as well: a subtask,
// or an outline of them, is made under the path the listing has it at, which a move leaves before
// the listing shows it, and a deletion leaves nothing to be made under.
const leaving = computed<boolean>(() => {
    const node = editedNode.value;
    return node !== undefined
        && (deleting.has(node.uuid) || [node, ...store.ancestorsOf(node.uuid)].some(({ uuid }) => moving.has(uuid)));
});

// Whether the task in the editor is being written, which holds back its saves, its moves and its
// deletion: by a save or a deletion of its own, or by a move of it or of a task above it, which takes
// it along. Each can outlast the editor it was asked from: Cancel while it runs, and open another
// task, which is not held back by it.
const writing = computed<boolean>(() => {
    const node = editedNode.value;
    return node !== undefined && (saving.has(node.uuid) || leaving.value);
});

// Whether a dialog opened from the editor is open over it: a subtask's, Quick add's, or the parent
// picker. Each is the next step taken from the task, which a save that closes leaves the editor open
// under, as the new-task dialog does: closed under it, the editor would leave it over the list, or,
// with a subtask typed into, be kept open by `keepUnsavedEdit` without reading the note it saved.
const editorCovered = computed<boolean>(() => newTaskDialogIsVisible.value
    || quickAddDialogIsVisible.value
    || showParentDialog.value);

// The edited task's path, kept after the editor closes: the dialog still draws it while it fades.
const editedPath = ref('');
watch(editedNode, (node) => {
    if (node) {
        editedPath.value = node.path;
    }
}, { immediate: true });

// What had focus when the editor opened, to have it again once the editor has closed: Vuetify gives
// it back only to a dialog's own activator, and the address opens this one.
let focusBeforeEditor: HTMLElement | null = null;
watch(() => editedNode.value !== undefined, (open) => {
    const element = document.activeElement;
    if (open && element instanceof HTMLElement && element !== document.body) {
        focusBeforeEditor = element;
    }
});

// Computed properties
const activeNodeId = computed<string | undefined>(() => {
    return selectedNode.value?.uuid;
});

// The tasks above the selected node, root first, as the sidebar draws them above it.
const selectedNodeAncestors = computed<TaskNode[]>(() => {
    if (selectedNode.value === undefined) {
        return [];
    }
    return ancestorsWithin(treeViewHolding.value, selectedNode.value.uuid) ?? store.ancestorsOf(selectedNode.value.uuid);
});

// The task a new one is created under: the selected task, or none when nothing is selected.
const newTaskParent = computed<UUID | null>(() => selectedNode.value?.uuid ?? null);

// Whether Add, Quick add and the Plan view's field have no task to add under: a saved search
// finding tasks chosen with no task in it. They would put one at the top of the tree, which is not
// where the search lists anything, and what they added need not be among what it finds. With all
// the tasks listed, the top is theirs, and so it is in a search only leaving tags out, which lists
// the tree as it stands less those branches: what they add there is listed at its top.
const nowhereToAdd = computed<boolean>(() => {
    if (selectedNode.value !== undefined || treeViewName.value === undefined) {
        return false;
    }
    const search = treeViewSearch.value;
    return search === undefined || findsTasks(parseTaskQuery(search.query));
});

// Utility function to sort tasks by due date/deadline
function sortTasksByDueDate(tasks: TaskNode[]): TaskNode[] {
    return tasks.slice().sort((task1, task2) => {
        // First sort by completion status (incomplete tasks first)
        const isDone1 = task1.metadata?.task?.status?.kind === 'done' || task1.metadata?.task?.status?.kind === 'canceled';
        const isDone2 = task2.metadata?.task?.status?.kind === 'done' || task2.metadata?.task?.status?.kind === 'canceled';
        
        if (isDone1 && !isDone2) {
            return 1; // task1 is done, task2 is not - task2 should come first
        }
        if (!isDone1 && isDone2) {
            return -1; // task2 is done, task1 is not - task1 should come first
        }
        
        // Both tasks have same completion status, sort by dates
        const dueBy1 = task1.metadata?.task?.due_by;
        const dueBy2 = task2.metadata?.task?.due_by;
        const deadline1 = task1.metadata?.task?.deadline;
        const deadline2 = task2.metadata?.task?.deadline;
        
        // Get the earliest relevant date for each task (prioritize due_by over deadline)
        const date1 = dueBy1 || deadline1;
        const date2 = dueBy2 || deadline2;
        
        // If both have dates, sort by earliest first, as a task's urgency reads them: a bare date
        // at the end of its day in moried's zone.
        if (date1 && date2) {
            const instant1 = taskInstant(date1, zones.zone, true) ?? NaN;
            const instant2 = taskInstant(date2, zones.zone, true) ?? NaN;
            if (instant1 < instant2) {
                return -1; // task1 is earlier
            } else if (instant1 > instant2) {
                return 1; // task2 is earlier
            } else {
                return 0; // same date, or one that cannot be read
            }
        }
        
        // If only one has a date, prioritize the one with the date
        if (date1 && !date2) {
            return -1; // task1 has date, task2 doesn't - task1 comes first
        }
        if (!date1 && date2) {
            return 1; // task2 has date, task1 doesn't - task2 comes first
        }
        
        // Neither has dates, maintain original order
        return 0;
    });
}

const taskStatuses = computed<Record<StatusKind, TaskNode[]>>(() => {
    const statuses = Object.fromEntries(
        STATUS_KINDS.map((kind) => [kind, [] as TaskNode[]]),
    ) as Record<StatusKind, TaskNode[]>;

    for (const task of selectedNodeDescendants.value) {
        // A task that names no status is read as Backlog, as the editor reads it, so the column
        // it sits in and the status it opens with agree.
        const kind: StatusKind = droppedStatuses.get(task.uuid) ?? task.metadata?.task?.status?.kind ?? 'backlog';
        // A kind with no column is not drawn: the frontmatter is whatever the file said.
        statuses[kind]?.push(task);
    }

    // Sort each status group by due date/deadline
    for (const kind of STATUS_KINDS) {
        statuses[kind] = sortTasksByDueDate(statuses[kind]);
    }
    return statuses;
});

const {
    search: treeSearch,
    terms: treeTerms,
    searching: treeSearching,
    filtered: filteredTree,
    open: treeOpenNodes,
    openAlso: openInTree,
} = useTaskTreeFilter(() => treeViewForest.value, hiddenTreeStatuses, openNodes, tagsAboveInView);

// The tags of the tasks above one the sidebar lists at its top, which a saved search lists without
// them: a tag left out by the sidebar's own search leaves it out for one of them, as it would leave
// it out of all the tasks. A task at the top of all of them has none.
function tagsAboveInView(item: TaskTreeItem): string[] {
    return store.ancestorsOf(item.uuid).flatMap((node) => tagsOf(node.metadata));
}

// The rows alone, for what depends on them and not on which of them were found.
const filteredForest = computed(() => filteredTree.value.items);

// Where the statuses start for a browser that has not chosen any yet: what the switch they replace
// hid, Done and Canceled, if it was on. Its key is dropped, having nothing left to say.
function hiddenBySwitch(): StatusKind[] {
    const hidden = localStorage.getItem('hide-completed-in-tree-view') === 'true';
    localStorage.removeItem('hide-completed-in-tree-view');
    return hidden ? ['done', 'canceled'] : [];
}

// Helper function to filter task list based on status
function filterTasksByStatus(tasks: TaskNode[], hideCompleted: boolean): TaskNode[] {
    return tasks.filter(task => {
        const kind: StatusKind = task.metadata?.task?.status?.kind ?? 'backlog';
        if (hideCompleted && (kind === 'done' || kind === 'canceled')) return false;
        return true;
    });
}

// What the list beside the tree holds: the selected task's descendants, the tasks a saved search
// finds with theirs, or every task. A search holds what it finds whatever statuses the tree hides,
// as all the tasks hold every task, so a task found is listed whether or not the sidebar draws it.
const selectedNodeDescendants = computed<TaskNode[]>(() => {
    // In a saved search, less the tasks it leaves out, as the sidebar draws none of them.
    const view = treeViewName.value;
    const shown = (tasks: TaskNode[]) => view === undefined ? tasks : tasks.filter((task) => !leftOutBy(view, task.uuid));
    if (activeNodeId.value !== undefined) {
        return shown(store.flattenDescendants(activeNodeId.value));
    }
    if (selectedSearchName.value !== undefined) {
        const listed = new Map<UUID, TaskNode>();
        for (const { uuid } of searchHoldings.value.get(selectedSearchName.value) ?? []) {
            for (const task of [store.node(uuid), ...store.flattenDescendants(uuid)]) {
                if (task !== undefined) {
                    listed.set(task.uuid, task);
                }
            }
        }
        return shown([...listed.values()]);
    }
    return store.allTasks;
});

const filteredSelectedNodeDescendants = computed<TaskNode[]>(() => {
    return filterTasksByStatus(selectedNodeDescendants.value, hideCompletedInItemView.value);
});

// Among the tasks the list holds, so the count follows the selection. A task in the backlog is not
// taken on yet and a done or canceled one is over, so neither is left, whatever the list and the
// tree hide. Counted from the Status view's columns, as the popover is, so the two agree on
// where a task naming no status belongs.
const tasksLeftCount = computed<number>(() => {
    return STATUS_KINDS
        .filter((kind) => kind !== 'backlog' && kind !== 'done' && kind !== 'canceled')
        .reduce((count, kind) => count + taskStatuses.value[kind].length, 0);
});

// On a phone the selected node's path follows the count and needs the room: "7 left".
const tasksLeftText = computed<string>(() => {
    const count = tasksLeftCount.value;
    if ((selectedNode.value !== undefined || selectedSearchName.value !== undefined) && display.xs.value) {
        return `${count} left`;
    }
    return `${count} ${count === 1 ? 'task' : 'tasks'} left`;
});

// Eisenhower Matrix computed properties
const eisenhowerQuadrants = computed(() => {
    const quadrants = {
        doFirst: [] as TaskNode[],      // High importance, High urgency
        schedule: [] as TaskNode[],     // High importance, Low urgency
        delegate: [] as TaskNode[],     // Low importance, High urgency
        unrated: [] as TaskNode[],
        eliminate: [] as TaskNode[],    // Low importance, Low urgency
    };

    for (const task of filteredSelectedNodeDescendants.value) {
        const importance = readImportance(task.metadata?.task?.importance);
        const isHighImportance = importance === 'medium' || importance === 'high';
        const isHighUrgency = isUrgent(store.urgency(task.uuid));
        if (!importance) {
            quadrants.unrated.push(task);
            continue;
        }

        if (isHighImportance && isHighUrgency) {
            quadrants.doFirst.push(task);
        } else if (isHighImportance && !isHighUrgency) {
            quadrants.schedule.push(task);
        } else if (!isHighImportance && isHighUrgency) {
            quadrants.delegate.push(task);
        } else {
            quadrants.eliminate.push(task);
        }
    }

    for (const tasks of Object.values(quadrants)) {
        tasks.sort((a, b) => compareUrgency(store.urgency(a.uuid), store.urgency(b.uuid)) || a.uuid.localeCompare(b.uuid));
    }
    return quadrants;
});

const viewModeOptions = computed(() => [
    ...(display.xs.value ? [{ text: 'Tree', icon: mdiFileTreeOutline, value: TREE_VIEW_MODE }] : []),
    { text: 'Plan', icon: mdiCalendarClockOutline, value: 'plan' },
    { text: 'Schedule', icon: mdiCalendarMultiselectOutline, value: 'schedule' },
    { text: 'Status', icon: mdiTrafficLightOutline, value: 'status' },
    { text: 'Eisenhower Matrix', icon: mdiGridLarge, value: 'eisenhower' },
]);

// URL management functions

// Where choosing a row in the tree goes: what is under it, listed in the view it is in. The editor
// would cover that list, so a task's row opens it from its own button instead. On a phone the list
// takes the tree's place, in the mode it was last in.
function treeRouteFor(node: TaskNode): RouteLocationRaw {
    return routeInView(node.uuid, display.xs.value ? { viewMode: descendantsViewMode.value } : {});
}

// Where choosing a task in the list goes: its editor, over the list as it is.
function listRouteFor(node: TaskNode): RouteLocationRaw {
    return routeInView(selection.value, { task: node.uuid });
}

// An address in the view the sidebar lists: the task `selectedNodeId` chosen in it, or none, in
// the view the list beside it is in, and the task `task` open in the editor over the list.
function routeInView(selectedNodeId: string | undefined, { task, viewMode = addressedViewMode.value }: { task?: string; viewMode?: string } = {}): RouteLocationRaw {
    return tasksRoute(selectedNodeId, viewMode, { task, view: treeViewName.value });
}

// Choosing a view chooses what it lists for the list beside it too, in the view the list is in.
function onTreeViewChosen(key: string) {
    void router.push(tasksRoute(undefined, addressedViewMode.value, { view: viewNameOfKey(key) }));
}

// The saved search open in the dialog to change, or none while it saves the tree's search afresh.
const searchDialogIsVisible = ref(false);
const searchEdited = ref<SavedSearch | undefined>(undefined);
const searchToSave = ref('');

function onSaveSearch(query: string) {
    searchEdited.value = undefined;
    searchToSave.value = query;
    searchDialogIsVisible.value = true;
}

function onEditSearch(search: SavedSearch) {
    searchEdited.value = search;
    searchDialogIsVisible.value = true;
}

// A search saved afresh is chosen, so what it finds is seen where it was saved, and the field it was
// typed in is emptied, as the search holds its words now. One renamed stays chosen under its new
// name, with its branches open as they were.
function onSearchSaved(search: SavedSearch, before: string | undefined) {
    if (before === undefined) {
        treeSearch.value = '';
        void router.push(tasksRoute(undefined, addressedViewMode.value, { view: search.name }));
        return;
    }
    if (before === search.name) {
        return;
    }
    const { [viewKeyOf(before)]: nodes, ...rest } = openNodesByView.value;
    openNodesByView.value = nodes === undefined ? rest : { ...rest, [viewKeyOf(search.name)]: nodes };
    if (addressedTreeView.value === before) {
        void router.replace(withTreeView(route, search.name));
    }
}

// A search deleted while chosen leaves all the tasks listed, as nothing chooses fewer, and one saved
// later under its name starts with its branches closed.
function onSearchRemoved(name: string) {
    const { [viewKeyOf(name)]: _, ...rest } = openNodesByView.value;
    openNodesByView.value = rest;
    if (addressedTreeView.value === name) {
        void router.replace(withTreeView(route, undefined));
    }
}

// Set while the view closes the editor itself, as Cancel and Delete do, for the navigation
// that closes it to pass `keepUnsavedEdit`.
let closingEditor = false;

// Closing the editor goes back to the list it was opened over: back through history when it was
// opened from that list, so Forward opens it again, and in place otherwise, as when a link in
// another view opened it, so that Back still leaves for that view.
function closeEditor(): void {
    if (route.query.task === undefined) {
        return;
    }
    const query = { ...route.query };
    delete query.task;
    const list = router.resolve({ path: route.path, query, hash: route.hash });
    closingEditor = true;
    if (router.options.history.state.back === list.fullPath) {
        router.back();
    }
    else {
        router.replace(list);
    }
}

// Focus back where it was before the editor opened, unless it has gone elsewhere meanwhile. A row's
// buttons in the tree are hidden until the row is hovered or holds focus, and a hidden button takes
// none, so its row takes it instead.
function returnFocus(): void {
    const element = focusBeforeEditor;
    focusBeforeEditor = null;
    if (element === null || !element.isConnected || (document.activeElement !== null && document.activeElement !== document.body)) {
        return;
    }
    element.focus();
    if (document.activeElement !== element) {
        element.parentElement?.closest<HTMLElement>('a[href], [tabindex]')?.focus();
    }
}

// The editor's button a dialog over it was opened from, to have focus again once that closes:
// Vuetify gives it back only to a dialog's own activator, and these open from the editor's events.
let focusInEditor: HTMLElement | null = null;
watch(() => newTaskDialogIsVisible.value || quickAddDialogIsVisible.value, async (open) => {
    const element = focusInEditor;
    if (open || element === null) {
        return;
    }
    focusInEditor = null;
    // A tick after the dialog closes, as Vuetify gives an activator its focus back.
    await nextTick();
    if (element.isConnected) {
        element.focus();
    }
});

function rememberFocusInEditor(): void {
    const element = document.activeElement;
    focusInEditor = element instanceof HTMLElement ? element : null;
}

// Back and Forward change the address, which closes the editor or puts another task in it. With an
// edit unsaved, that is refused as Escape and a click outside are, unless the view is closing the
// editor itself. A new task's draft goes with the view, and is kept from leaving it too.
function keepUnsavedEdit(to: RouteLocationNormalized): boolean {
    const closing = closingEditor;
    closingEditor = false;
    if (newTaskDialogRef.value?.isModified) {
        newTaskDialogRef.value.bounce();
        return false;
    }
    if (closing || editedNode.value === undefined || !taskEditorRef.value?.isModified) {
        return true;
    }
    if (isTasksRoute(to) && to.query.task === route.query.task) {
        return true;
    }
    editorDialogRef.value?.animateClick();
    return false;
}

onBeforeRouteUpdate(keepUnsavedEdit);
onBeforeRouteLeave(keepUnsavedEdit);
// A navigation another guard refuses never reaches `keepUnsavedEdit`, as when a dialog over the
// editor takes Back for itself, and the flag would let the next one through.
onUnmounted(router.afterEach(() => {
    closingEditor = false;
}));

// Opens the tree down to the task `id`, so that its row is drawn: in the tree drawn without a
// search, and in the one drawn while a search is under way, which opens and closes apart. In a
// saved search, only from the task it lists `id` under: one above that may be listed as well, and
// opening it would draw what else it holds.
function openUpTo(id: UUID) {
    const above = ancestorsWithin(treeViewHolding.value, id) ?? store.ancestorsOf(id);
    openInTree(above.map((node) => node.uuid));
}

// Where the task `id` went once moved, rather than leave it to vanish into a closed task or behind
// the closed tasks folded beside it. The tree is handed the listing that shows the move only when
// the view is drawn next.
async function showMoved(id: UUID) {
    openUpTo(id);
    await nextTick();
    taskTreeRef.value?.reveal(id);
}

// Whether the sidebar's view holds the selected task, at its top or under a task it lists there,
// of a status the tree hides or not: all the tasks do, and a saved search does once the searches
// are read and it finds the task or one above it. Not by `readAt`, which a save of the settings
// leaves null until the listing is synced after it, and for as long as that sync fails, with the
// searches in hand all the same.
const selectedHeld = computed<boolean>(() => {
    const node = selectedNode.value;
    return node !== undefined && (treeViewName.value === undefined || ancestorsWithin(treeViewHolding.value, node.uuid) !== undefined);
});

// Opens the tree down to the selected task, in the view it is listed in, which may change with it,
// and as the view opens on one: the listing may be in already, read by another view, and stay as it
// is, as a sync finding nothing changed keeps it. In a saved search, only once it holds the task:
// until the searches are read it holds nothing to open the task from, and every task above it would
// be opened, drawing what else one the search lists as well holds.
watch([selectedNode, treeViewKey, selectedHeld], ([node, , held]) => {
    if (node && held) {
        openUpTo(node.uuid);
    }
}, { immediate: true });

// Lifecycle hooks
onMounted(async () => {
    document.title = `Tasks | ${import.meta.env.VITE_APP_NAME}`;
    window.addEventListener('focus', onWindowFocus);
    await load(true);
    try {
        await usePlansStore().loadAll();
    }
    catch (failure) {
        planHistoryError.value = String(failure);
    }
});

onUnmounted(() => {
    window.removeEventListener('focus', onWindowFocus);
});

function onWindowFocus() {
    load();
}

// Event handlers for UI interactions
// Going to the tree from a list it opened goes back to it through history, so the tree a task was
// chosen in and that task's list stay two entries however often one is left for the other. The
// tree is then as it was left, with the task chosen in it before this one.
function onViewModeChange(newViewMode: string) {
    if (newViewMode === TREE_VIEW_MODE && cameFromTree()) {
        router.back();
        return;
    }
    void router.push(routeInView(selection.value, { viewMode: newViewMode }));
}

// Whether Back leads to the tree of the view the sidebar lists, with no editor over it.
function cameFromTree(): boolean {
    const back = router.options.history.state.back;
    if (typeof back !== 'string') {
        return false;
    }
    const before = router.resolve(back);
    return isTasksRoute(before)
        && viewModeOf(before) === TREE_VIEW_MODE
        && treeViewOf(before) === treeViewName.value
        && before.query.task === undefined;
}

// Methods
function newTask() {
    newTaskStart.value = newTaskParent.value;
    newTaskDialogIsVisible.value = true;
}

function onAddChildTask(id: UUID) {
    newTaskStart.value = id;
    newTaskDialogIsVisible.value = true;
}

// From the editor: a task under the one it holds, in the new-task dialog over it. Not under one being
// moved or deleted, as the editor's button says.
function onAddSubtask() {
    if (editedNode.value && !leaving.value) {
        rememberFocusInEditor();
        newTaskStart.value = editedNode.value.uuid;
        newTaskDialogIsVisible.value = true;
    }
}

// From a row's own button: the task's editor over the list as it is, as from the list.
function onEditTask(id: UUID) {
    router.push(routeInView(selection.value, { task: id }));
}

// The menu stays open for its switch, so it is closed here rather than left over the dialog.
function openQuickAdd() {
    itemViewMenuIsVisible.value = false;
    quickAddStart.value = newTaskParent.value;
    quickAddDialogIsVisible.value = true;
}

// From the editor: tasks under the one it holds, in the quick-add dialog over it. Not under one being
// moved or deleted, as for a single task.
function onQuickAddSubtasks() {
    if (editedNode.value && !leaving.value) {
        rememberFocusInEditor();
        quickAddStart.value = editedNode.value.uuid;
        quickAddDialogIsVisible.value = true;
    }
}

async function onEditedTaskSave(task: Task, close: boolean) {
    const node = editedNode.value;
    if (node === undefined || writing.value) {
        return;
    }
    // The editor that asked for the save. Closed while it runs, the next one opened on the task is
    // drawn anew.
    const editor = taskEditorRef.value;
    saving.add(node.uuid);
    let written: TaskWritten | undefined;
    try {
        // The forest is derived from the file listing, so there is nothing to update by hand:
        // saving waits until the write is visible in the listing, and the tree follows from that.
        written = await store.save(task, node.path);
    }
    catch (e) {
        if (!(e instanceof SavedUnlisted)) {
            // The editor stays open with what was typed, so it can be tried again, unless it was
            // closed while the save ran, or left for another task.
            const held = taskEditorRef.value === editor && editedNode.value?.uuid === task.uuid;
            tellFailure(`Could not save "${task.title}": ${e instanceof Error ? e.message : String(e)}`, held ? undefined : draftText(task));
            saving.delete(node.uuid);
            return;
        }
        // Saved all the same, so the editor counts its next change from this write.
        written = e.written;
        tellFailure(`Saved "${task.title}", but ${e.message}`);
    }
    // Closed once written, where that was asked for, unless something was typed while the save ran,
    // which the editor left open keeps, unsaved, as it does after a save that leaves it open; or
    // unless a dialog was opened over it meanwhile. Only the editor that asked: one closed while the
    // save ran and opened again is a reading of the task begun since, which is its reader's to close.
    if (close && !editorCovered.value && editedNode.value?.uuid === task.uuid && taskEditorRef.value === editor
        && !editor?.typedSince(task)) {
        saving.delete(node.uuid);
        closeEditor();
        return;
    }
    // The editor stays open for the next change, unless Cancel closed it meanwhile, and reads the
    // note again to count that change from. Until then it still holds this one as unsaved.
    try {
        if (editedNode.value?.uuid === task.uuid) {
            await taskEditorRef.value?.saved(task, written);
        }
    }
    catch (e) {
        error.value = `Saved "${task.title}", but could not read it again: ${e instanceof Error ? e.message : String(e)}`;
    }
    finally {
        saving.delete(node.uuid);
    }
}

async function onTaskStatusChange(task: TaskNode, status: Status) {
    // A second drop before the first is written would read the note the first is still changing.
    if (droppedStatuses.has(task.uuid)) {
        return;
    }
    droppedStatuses.set(task.uuid, status.kind);
    try {
        await store.setStatus(task.path, status, task.version);
    }
    catch (e) {
        // Written all the same, though the board goes on drawing the task where it was.
        tellFailure(e instanceof SavedUnlisted
            ? `Moved "${task.title}" to ${STATUS_LABEL[status.kind]}, but ${e.message}`
            : `Could not move "${task.title}" to ${STATUS_LABEL[status.kind]}: ${e instanceof Error ? e.message : String(e)}`);
    }
    finally {
        droppedStatuses.delete(task.uuid);
    }
}

async function onEditedTaskDelete(path: string, version: string) {
    const uuid = store.idByPath(path);
    // Not again while it runs, nor during a save or a move, as the editor's button says.
    if (!uuid || writing.value) {
        return;
    }
    // The view the sidebar lists the task in, which it leaves once deleted, and what the task is
    // called, should a refusal find the listing without it.
    const view = treeViewName.value;
    const named = store.node(uuid)?.title;
    deleting.add(uuid);
    try {
        await store.remove(path, version);
    }
    catch (e) {
        // The task deleted, not one opened since, as the listing has it by then.
        tellFailure(`Could not delete "${store.node(uuid)?.title || named || 'Untitled'}": ${e instanceof Error ? e.message : String(e)}`);
        return;
    }
    finally {
        deleting.delete(uuid);
    }
    // The deletion can outlast the editor it was asked from: Cancel while it runs, and open another
    // task. Only an editor open on the task deleted closes, as it has nothing left to show; one on
    // another holds what is being typed now. The list of what was under the task went with it, and
    // the view it was chosen in lists what is left, as its head in the path does, under the editor
    // of another task if one is open. Read from the address, as the listing no longer holds the
    // task to select.
    const open = route.query.task;
    const editing = open === uuid;
    if (route.params.selectedNodeId === uuid) {
        if (editing) {
            closingEditor = true;
        }
        router.replace(tasksRoute(undefined, addressedViewMode.value, { view, task: !editing && typeof open === 'string' ? open : undefined }));
    }
    else if (editing) {
        closeEditor();
    }
}

async function onParentChosen(newParentUuid: UUID | null) {
    if (!editedNode.value) {
        return;
    }

    // The address names the task by its UUID, which a move keeps, so it needs no new one.
    const id = editedNode.value.uuid;
    moving.add(id);
    try {
        await store.move(id, newParentUuid);
        // Where it went, as for a task dropped in the tree, to be seen once the editor closes.
        await showMoved(id);
    } catch (e) {
        console.error('Failed to move task:', e);
        tellFailure(e instanceof Error ? e.message : 'Failed to move task');
    } finally {
        moving.delete(id);
    }
}

// A task dropped on another in the tree.
async function onTaskMove(id: UUID, parent: UUID | null) {
    const title = store.node(id)?.title || 'Untitled';
    try {
        await store.move(id, parent);
        await showMoved(id);
    }
    catch (e) {
        tellFailure(`Could not move "${title}": ${e instanceof Error ? e.message : String(e)}`);
    }
}

// Not while a save runs, as in the new-task dialog: it writes to the path it started with, which a
// move meanwhile would leave behind. Nor while a move runs, as the editor's button says.
function showChangeParentDialog() {
    if (editedNode.value && !writing.value) {
        showParentDialog.value = true;
    }
}

// `primed` is true only for the very first load, which reads the cached `.tasks/` rows before
// asking the server, so the tree paints without waiting for the whole listing to sync.
async function load(primed = false) {
    error.value = null;
    try {
        await (primed ? store.init() : store.refresh());
    }
    catch (e) {
        if (axios.isAxiosError(e) && e.response?.status === 401) {
            // Unauthorized
            emit('tokenExpired', () => load());
            return;
        }
        // Unhandled errors
        error.value = e.toString();
    }
}
</script>

<style scoped lang="scss">
#tasks-next {
    height: 100%;
    user-select: none;
}

/* Mobile responsive adjustments for main container */
@media (max-width: 959px) { /* md breakpoint in Vuetify 2 */
    #tasks-next {
        padding: 4px;
    }
}

/* The buttons' labels go by the toolbar's own width, not the window's: the list shares the window
   with the drawer and the tree, and labels too wide for the toolbar push the view modes out of it.
   Without them a button is square, as a minimum width kept for a label is room the toolbar runs
   out of on a phone. Labelled, the buttons take 786px. */
.item-toolbar {
    container-type: inline-size;
}

@container (width < 800px) {
    .toolbar-label {
        display: none;
    }

    .toolbar-button {
        min-width: 0;
        padding: 0;
        aspect-ratio: 1;
    }
}

.app-bar-title {
    display: flex;
    align-items: center;
    white-space: nowrap;
}

.app-bar-count,
.app-bar-separator {
    flex: none;
}

.app-bar-separator {
    margin: 0 0.3em;
}

.app-bar-ancestors,
.app-bar-current {
    overflow: hidden;
    text-overflow: ellipsis;
}

/* In the path's own colour, so the selected task still stands out from the ones above it. */
.app-bar-link {
    color: inherit;
    text-decoration: none;

    &:hover,
    &:focus-visible {
        text-decoration: underline;
    }
}

/* The ancestors give way long before the selected task's own title does, which is what the bar is
   about; they keep room for an ellipsis, so the path still reads as one. */
.app-bar-ancestors {
    flex: 0 10000 auto;
    min-width: 1.2em;
}

.app-bar-current {
    flex: 0 1 auto;
    min-width: 0;
}

// Shaded as a v-overlay shades what lies under it.
.loading {
    position: fixed;
    inset: 0;
    z-index: 20;
    background: rgba(0, 0, 0, 0.32);
}

/* Not Vuetify's `d-flex`, which is `!important` and would keep the tree drawn while `v-show` hides
   it. */
.task-tree-container {
    display: flex;
    flex-direction: column;
    width: 300px;
}

.tree-search {
    padding: 8px 8px 4px;
}

.tree-view-picker {
    padding: 8px 8px 0;
}

.tree-view-count {
    font-size: 0.85em;
}

/* The tree and the list each take all the room under the toolbar, one at a time. The toolbar is the
   list's, and holds the buttons that choose between the two, so the list's box is dissolved for it
   to stand above the tree as well. A phone is told by Vuetify's `xs`, which also says which of the
   two is shown, rather than by a media query: where a pixel ratio that is not whole leaves the
   window between 599px and 600px wide, a query for 599px said otherwise, and the tree was left no
   room for a single row. */
.phone {
    .item-view {
        display: contents !important;
    }

    .item-toolbar {
        order: 1;
    }

    .item-alert {
        order: 2;
    }

    .task-tree-container,
    .view-container {
        order: 3;
        flex: 1 1 0;
        min-height: 0;
    }

    .task-tree-container {
        width: 100%;
    }
}

.item-view {
    flex: 1 1 0;
    min-width: 0;
}

/* Mobile responsive adjustments for item view */
@media (max-width: 959px) { /* md breakpoint in Vuetify 2 */
    .item-view {
        min-height: 0; /* Allow shrinking on mobile */
    }
}

.view-container {
    flex: 1 1 0;
    display: flex;
    flex-direction: row;
    overflow: hidden;
}
</style>
