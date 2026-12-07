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
