import type { RouteLocationNamedRaw, RouteLocationNormalized, RouteParamsGeneric, RouteRecordNameGeneric } from 'vue-router';

// An address as the router reads one, resolved or not.
type ReadAddress = { readonly name?: RouteRecordNameGeneric | null; readonly params: RouteParamsGeneric };

// The task view's addresses: one for all the tasks, and one for a saved search the sidebar lists in
// place of them, which names it in the path before the task chosen in it, as a task is chosen from
// what the view lists.
export const TASKS_ROUTE = 'TasksNextWithParams';
export const TASKS_IN_VIEW_ROUTE = 'TasksNextInView';

// The task view's address: the saved search the sidebar lists, if any, the node selected in its
// tree (`_` for none), whose descendants it lists, the view it lists them in, and in its query the
// task open in the editor over the list, if any. An address rather than a navigation, so a link
// can point where a click would go and still be opened in a new tab. The editor is a query on the
// list's address, so closing it leaves the list as it was.
export function tasksRoute(selectedNodeId?: string, viewMode?: string, { task, view }: { task?: string; view?: string } = {}): RouteLocationNamedRaw {
    const params = {
        selectedNodeId: selectedNodeId || '_',
        viewMode: viewMode || 'plan',
    };
    return {
        ...(view === undefined
            ? { name: TASKS_ROUTE, params }
            : { name: TASKS_IN_VIEW_ROUTE, params: { view: segmentOfView(view), ...params } }),
        ...(task ? { query: { task } } : {}),
    };
}

// Whether an address is the task view's, whichever view its sidebar lists.
export function isTasksRoute(route: Pick<ReadAddress, 'name'>): boolean {
    return route.name === TASKS_ROUTE || route.name === TASKS_IN_VIEW_ROUTE;
}

// The name of the saved search an address names for the sidebar to list, if it names one.
export function treeViewOf(route: ReadAddress): string | undefined {
    const segment = route.name === TASKS_IN_VIEW_ROUTE ? route.params.view : undefined;
    const name = typeof segment === 'string' ? viewOfSegment(segment) : '';
    return name === '' ? undefined : name;
}

// The task view's address `route` as it is but for the saved search it names.
export function withTreeView(route: RouteLocationNormalized, view: string | undefined): RouteLocationNamedRaw {
    const { selectedNodeId, viewMode } = route.params;
    return {
        ...tasksRoute(String(selectedNodeId), String(viewMode), { view }),
        query: route.query,
        hash: route.hash,
    };
}

// A saved search's name as the segment of the path naming it. A browser takes the segment `.` or
// `..`, written `%2E` or not, for where it is or the one above and drops it, so those two names are
// marked with a `~` in front, as is one that starts with one, to tell it from them.
function segmentOfView(name: string): string {
    return name === '.' || name === '..' || name.startsWith('~') ? `~${name}` : name;
}

function viewOfSegment(segment: string): string {
    return segment.startsWith('~') ? segment.slice(1) : segment;
}

// A task opened from outside the list it is in: selected, in its editor, in the saved search
// `view` if one is given.
export function taskRoute(uuid: string, viewMode?: string, view?: string): RouteLocationNamedRaw {
    return tasksRoute(uuid, viewMode, { task: uuid, view });
}

// The ways the list beside the tree draws what is under the task chosen in it.
export const LIST_VIEW_MODES = ['plan', 'schedule', 'status', 'eisenhower'] as const;
export type ListViewMode = typeof LIST_VIEW_MODES[number];

// On a phone the tree and the list each take the whole screen, one at a time, so there the tree is
// a view mode of its own beside the list's. A wider window given the address of the tree draws it
// where it always is, beside the list, which is then in the mode it was last in.
export const TREE_VIEW_MODE = 'tree';
export type ViewMode = ListViewMode | typeof TREE_VIEW_MODE;

export function isListViewMode(value: unknown): value is ListViewMode {
    return (LIST_VIEW_MODES as readonly unknown[]).includes(value);
}

// The view mode an address names. One naming none the view knows is read as the plan, which is
// what the view drew for such an address before it read the mode at all.
export function viewModeOf(route: ReadAddress): ViewMode {
    const { viewMode } = route.params;
    return viewMode === TREE_VIEW_MODE || isListViewMode(viewMode) ? viewMode : 'plan';
}

// The view modes last used, kept in this browser alone, as the other choices of how the tasks are
// drawn are: the last of all, which a phone opens the tasks in, and the last of the list's, which
// is where choosing a task in the tree goes on a phone.
export const LAST_VIEW_MODE_KEY = 'tasks-last-view-mode';
export const LAST_LIST_VIEW_MODE_KEY = 'tasks-last-list-view-mode';

// Whether the window is as narrow as a phone's, as Vuetify's `xs` says, for where no component is
// there to ask it: by `innerWidth`, as Vuetify reads it, rounded to a whole pixel. A media query
// reads the width as it is, and a window a fraction of a pixel under 600px wide would open on the
// tree drawn beside the list.
function isPhone(): boolean {
    return typeof window !== 'undefined' && window.innerWidth < 600;
}

function stored(key: string): unknown {
    try {
        return JSON.parse(localStorage.getItem(key) ?? 'null');
    }
    catch {
        return null;
    }
}

// The mode the list is in at an address: the one it names, or while it names the tree, the one the
// list was last in, as the view draws it beside the tree.
export function listViewModeOf(route: ReadAddress): ListViewMode {
    const mode = viewModeOf(route);
    if (mode !== TREE_VIEW_MODE) {
        return mode;
    }
    const last = stored(LAST_LIST_VIEW_MODE_KEY);
    return isListViewMode(last) ? last : 'plan';
}

// The view mode the tasks open in when an address names none: on a phone the one last used there,
// or the tree before any was, as the tree is where the tasks are found; in a wider window the plan,
// as ever.
export function openingViewMode(): ViewMode {
    if (!isPhone()) {
        return 'plan';
    }
    const last = stored(LAST_VIEW_MODE_KEY);
    return last === TREE_VIEW_MODE || isListViewMode(last) ? last : TREE_VIEW_MODE;
}
