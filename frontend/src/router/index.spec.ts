import { createApp } from 'vue';
import { afterEach, describe, expect, it, vi } from 'vitest';

// The suites run in Node, where web history has no `window` to read the location from.
vi.mock('vue-router', async (importOriginal) => {
    const original = await importOriginal<typeof import('vue-router')>();
    return {
        ...original,
        createWebHistory: () => original.createMemoryHistory(),
    };
});
// Navigating loads the view, and this config has no plugin to compile a single-file component.
vi.mock('@/views/Calendar.vue', () => ({ default: {} }));
vi.mock('@/views/TasksNext.vue', () => ({ default: {} }));
vi.mock('@/views/Note.vue', () => ({ default: {} }));
vi.mock('@/views/Files.vue', () => ({ default: {} }));

import { RouterLink } from 'vue-router';
import { FILE_KINDS } from '@/file-kinds';
import router from '@/router';
import { LAST_LIST_VIEW_MODE_KEY, LAST_VIEW_MODE_KEY, listViewModeOf, taskRoute, tasksRoute, treeViewOf, viewModeOf, withTreeView } from '@/task-route';

// Vuetify's `v-list-item` takes its active state from RouterLink's, so asking RouterLink is
// asking whether the sidebar highlights the item.
function isLinkActive(to: string): boolean {
    const app = createApp({});
    app.use(router);
    return app.runWithContext(() => RouterLink.useLink({ to }).isActive.value);
}

describe('sidebar links to a redirecting route', () => {
    it('stay active on the calendar the redirect lands on', async () => {
        await router.push('/calendar');
        expect(router.currentRoute.value.name).toBe('CalendarWithDate');
        expect(isLinkActive('/calendar')).toBe(true);
        expect(isLinkActive('/tasks-next')).toBe(false);

        await router.push('/calendar/week/2026/09/16');
        expect(isLinkActive('/calendar')).toBe(true);
    });

    it('stay active on the tasks view the redirect lands on', async () => {
        await router.push('/tasks-next');
        expect(router.currentRoute.value.name).toBe('TasksNextWithParams');
        expect(isLinkActive('/tasks-next')).toBe(true);
        expect(isLinkActive('/calendar')).toBe(false);

        await router.push('/tasks-next/_/descendants/status');
        expect(isLinkActive('/tasks-next')).toBe(true);

        // A saved search's view is a route of its own, but the tasks' as well.
        await router.push('/tasks-next/views/Projects/_/descendants/status');
        expect(router.currentRoute.value.name).toBe('TasksNextInView');
        expect(isLinkActive('/tasks-next')).toBe(true);
    });
});

describe('the Files view', () => {
    it('lists every file without a kind', async () => {
        await router.push('/files');
        expect(router.currentRoute.value.name).toBe('Files');
        expect(router.currentRoute.value.params.kind).toBeFalsy();
    });

    it('opens a tab by the kind it lists, keeping the sidebar link active', async () => {
        await router.push('/files/media?q=%23photo');
        expect(router.currentRoute.value.name).toBe('Files');
        expect(router.currentRoute.value.params.kind).toBe('media');
        expect(router.currentRoute.value.query.q).toBe('#photo');
        expect(isLinkActive('/files')).toBe(true);
    });

    it('has a tab for every kind of file', () => {
        for (const kind of FILE_KINDS) {
            expect(router.resolve(`/files/${kind}`).params.kind).toBe(kind);
        }
    });

    it('has no tab for any other kind', () => {
        expect(router.resolve('/files/settings').matched).toEqual([]);
    });
});

describe('creating a note', () => {
    const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.md$/;

    it('puts it at the root by default', async () => {
        await router.push({ name: 'Create' });
        const { params, query } = router.currentRoute.value;
        expect(router.currentRoute.value.name).toBe('Note');
        expect(params.path).toHaveLength(1);
        expect((params.path as string[])[0]).toMatch(uuid);
        expect(query.mode).toBe('create');
    });

    it('puts it in the directory its parent covers', async () => {
        await router.push({ name: 'Create', query: { parent: 'a/b.md' } });
        const { params, query } = router.currentRoute.value;
        const path = params.path as string[];
        expect(path.slice(0, 2)).toEqual(['a', 'b']);
        expect(path).toHaveLength(3);
        expect(path[2]).toMatch(uuid);
        expect(query.mode).toBe('create');
    });

    it('starts a root note when the parent is not a single path', async () => {
        await router.push({ name: 'Create', query: { parent: ['a.md', 'b.md'] } });
        expect(router.currentRoute.value.params.path).toHaveLength(1);
    });

    it('keeps the template when a parent is given too', async () => {
        await router.push({ name: 'Create', query: { from: 'x.template', parent: 'a/b.md' } });
        const { params, query } = router.currentRoute.value;
        expect((params.path as string[]).slice(0, 2)).toEqual(['a', 'b']);
        expect(query.template).toBe('x.template');
        expect(query.mode).toBe('create');
    });

    it.each([
        ['empty', ''],
        ['a bare slash', '/'],
        ['a trailing slash', 'foo/bar/'],
        ['a hidden directory', '.tasks/a.md'],
        ['a parent directory', '../../x.md'],
        ['a file no note covers', 'notes/todo.txt'],
    ])('starts a root note when the parent is %s', async (_name, parent) => {
        await router.push({ name: 'Create', query: { parent } });
        const path = router.currentRoute.value.params.path as string[];
        expect(path).toHaveLength(1);
        expect(path[0]).toMatch(uuid);
    });
});

describe('the task view\'s addresses', () => {
    const id = '00000001-0000-4000-8000-000000000000';

    it('opens a task selected, in its editor, over the plan view', () => {
        expect(router.resolve(taskRoute(id)).fullPath).toBe(`/tasks-next/${id}/descendants/plan?task=${id}`);
    });

    it('stands for no selection with `_`', () => {
        expect(router.resolve(tasksRoute()).fullPath).toBe('/tasks-next/_/descendants/plan');
    });

    it('opens a task in its editor over another\'s list', () => {
        expect(router.resolve(tasksRoute('_', 'status', { task: id })).fullPath).toBe(`/tasks-next/_/descendants/status?task=${id}`);
    });

    it('opens the sidebar\'s link on the plan view of all tasks', async () => {
        await router.push('/tasks-next');
        expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/plan');
    });

    // A phone shows the tree or the list, one at a time, and opens on the one it last showed.
    describe('opened on a phone', () => {
        function phone(last: string | null, width = 360): void {
            vi.stubGlobal('window', { innerWidth: width });
            vi.stubGlobal('localStorage', { getItem: (key: string) => key === LAST_VIEW_MODE_KEY ? last : null });
        }

        afterEach(() => {
            vi.unstubAllGlobals();
        });

        it('opens the sidebar\'s link on the tree before any view mode was used', async () => {
            phone(null);
            await router.push('/tasks-next');
            expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/tree');
        });

        it('opens the sidebar\'s link on the view mode last used', async () => {
            phone('"status"');
            await router.push('/tasks-next');
            expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/status');
        });

        it('opens the sidebar\'s link on the tree where what was kept is no view mode', async () => {
            for (const kept of ['"board"', '{', '7']) {
                phone(kept);
                await router.push('/tasks-next');
                expect(router.currentRoute.value.fullPath, kept).toBe('/tasks-next/_/descendants/tree');
            }
        });

        // Where Vuetify's `xs` ends, as the view draws the tree beside the list from there on.
        it('opens the sidebar\'s link on the plan in a window 600px wide', async () => {
            phone('"tree"', 600);
            await router.push('/tasks-next');
            expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/plan');
            phone('"tree"', 599);
            await router.push('/tasks-next');
            expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/tree');
        });
    });

    it('reads an address naming no view mode the view knows as the plan', () => {
        expect(viewModeOf(router.resolve('/tasks-next/_/descendants/board'))).toBe('plan');
        expect(viewModeOf(router.resolve('/tasks-next/_/descendants/tree'))).toBe('tree');
        expect(viewModeOf(router.resolve('/tasks-next/views/Projects/_/descendants/status'))).toBe('status');
    });

    // What is drawn beside the tree, and in its place on a phone, while an address names the tree.
    it('reads the list\'s mode at an address naming the tree as the one it was last in', () => {
        const tree = router.resolve('/tasks-next/_/descendants/tree');
        try {
            for (const [kept, mode] of [['"status"', 'status'], [null, 'plan'], ['"tree"', 'plan'], ['{', 'plan']] as const) {
                vi.stubGlobal('localStorage', { getItem: (key: string) => key === LAST_LIST_VIEW_MODE_KEY ? kept : null });
                expect(listViewModeOf(tree), String(kept)).toBe(mode);
                expect(listViewModeOf(router.resolve('/tasks-next/_/descendants/schedule')), String(kept)).toBe('schedule');
            }
        }
        finally {
            vi.unstubAllGlobals();
        }
    });

    // Where the editor was a tab beside the list.
    it('takes the editor\'s old address to the task\'s list with its editor open', async () => {
        await router.push(`/tasks-next/${id}/selected/schedule`);
        expect(router.currentRoute.value.fullPath).toBe(`/tasks-next/${id}/descendants/schedule?task=${id}`);
    });

    it('takes the old address of an empty editor to the list alone', async () => {
        await router.push('/tasks-next/_/selected/status');
        expect(router.currentRoute.value.fullPath).toBe('/tasks-next/_/descendants/status');
    });

    // A name is the user's own words, and the address must give back each one it was made from,
    // including one that reads as a path, an escape, the empty selection, a task or another key, and
    // one a browser would read as where the path is or the one above.
    it('gives back the name of the saved search it names, whatever it holds, with a task or none', async () => {
        const names = ['研究 / 今', 'a/b', '100%', 'a%2Fb', '?x#y', '&task=x', '.', '..', '~', '~.', '~~x', '_', 'views', id, ' spaced ', '+'];
        for (const name of names) {
            for (const selected of ['_', id]) {
                const { fullPath } = router.resolve(tasksRoute(selected, 'status', { task: id, view: name }));
                // As a browser reads it, which drops a segment `.`, and `..` with the one before it.
                const url = new URL(fullPath, 'http://localhost');
                await router.push(url.pathname + url.search + url.hash);
                const route = router.currentRoute.value;
                expect(route.name).toBe('TasksNextInView');
                expect(route.params.selectedNodeId).toBe(selected);
                expect(treeViewOf(route)).toBe(name);
                expect(route.query.task).toBe(id);
            }
        }
    });

    it('names the saved search in the path, before the task chosen in it', () => {
        expect(router.resolve(taskRoute(id, 'status', 'Projects')).fullPath).toBe(`/tasks-next/views/Projects/${id}/descendants/status?task=${id}`);
        expect(router.resolve(tasksRoute(undefined, 'status', { view: 'Projects' })).fullPath).toBe('/tasks-next/views/Projects/_/descendants/status');
    });

    it('names no saved search for all the tasks', () => {
        const route = router.resolve(tasksRoute('_', 'status'));
        expect(route.fullPath).toBe('/tasks-next/_/descendants/status');
        expect(treeViewOf(route)).toBeUndefined();
    });

    it('changes the saved search an address names, and nothing else of it', async () => {
        await router.push(`/tasks-next/views/Projects/${id}/descendants/status?task=${id}#notes`);
        const route = router.currentRoute.value;
        expect(router.resolve(withTreeView(route, 'Areas')).fullPath).toBe(`/tasks-next/views/Areas/${id}/descendants/status?task=${id}#notes`);
        expect(router.resolve(withTreeView(route, undefined)).fullPath).toBe(`/tasks-next/${id}/descendants/status?task=${id}#notes`);
    });
});
