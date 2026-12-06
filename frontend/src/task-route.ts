import type { LocationQuery, RouteLocationRaw } from 'vue-router';

// The task view's address: the node selected in its tree (`_` for none), whose descendants it lists,
// the view it lists them in, and in its query the saved search the sidebar lists in place of all
// the tasks, if any, and the task open in the editor over the list, if any. An address rather than
// a navigation, so a link can point where a click would go and still be opened in a new tab. The
// editor is a query on the list's address, so closing it leaves the list as it was; so is the saved
// search, so that the address names it with a task chosen in it as without one, and keeps it for a
// bookmark, a new tab and Back alike.
export function tasksRoute(selectedNodeId?: string, viewMode?: string, { task, view }: { task?: string; view?: string } = {}): RouteLocationRaw {
    const query = {
        ...(view === undefined ? {} : { view }),
        ...(task ? { task } : {}),
    };
    return {
        name: 'TasksNextWithParams',
        params: {
            selectedNodeId: selectedNodeId || '_',
            viewMode: viewMode || 'plan',
        },
        ...(Object.keys(query).length > 0 ? { query } : {}),
    };
}

// The name of the saved search an address names for the sidebar to list, if it names one.
export function treeViewOf(query: LocationQuery): string | undefined {
    const view = query.view;
    return typeof view === 'string' && view !== '' ? view : undefined;
}

// A task opened from outside the list it is in: selected, in its editor, in the saved search
// `view` if one is given.
export function taskRoute(uuid: string, viewMode?: string, view?: string): RouteLocationRaw {
    return tasksRoute(uuid, viewMode, { task: uuid, view });
}
