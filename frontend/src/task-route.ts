import type { RouteLocationRaw } from 'vue-router';

// A saved search chosen where a task would be: the view lists the tasks it finds and what is under
// them, as it lists a task's descendants. Its name follows the prefix, which no UUID starts with.
const SEARCH_PREFIX = 'search:';

export function searchSelection(name: string): string {
    return SEARCH_PREFIX + name;
}

// The name of the saved search an address chooses, if it chooses one.
export function searchNameOf(selectedNodeId: unknown): string | undefined {
    return typeof selectedNodeId === 'string' && selectedNodeId.startsWith(SEARCH_PREFIX) ? selectedNodeId.slice(SEARCH_PREFIX.length) : undefined;
}

// The task view's address: the node selected in its tree (`_` for none), whose descendants it lists,
// the view it lists them in, and the task open in the editor over the list, if any. An address
// rather than a navigation, so a link can point where a click would go and still be opened in a new
// tab. The editor is a query on the list's address, so closing it leaves the list as it was.
export function tasksRoute(selectedNodeId?: string, viewMode?: string, task?: string): RouteLocationRaw {
    return {
        name: 'TasksNextWithParams',
        params: {
            selectedNodeId: selectedNodeId || '_',
            viewMode: viewMode || 'plan',
        },
        ...(task ? { query: { task } } : {}),
    };
}

// A task opened from outside the list it is in: selected, in its editor.
export function taskRoute(uuid: string, viewMode?: string): RouteLocationRaw {
    return tasksRoute(uuid, viewMode, uuid);
}
