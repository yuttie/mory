import { createRouter, createWebHistory } from 'vue-router';
import type { RouteRecordRaw } from 'vue-router';

import { canHaveChildNote, childNotePath } from '@/note-forest';
import { openingViewMode } from '@/task-route';

const Home      = () => import('../views/Home.vue');
const Calendar  = () => import('../views/Calendar.vue');
const Tasks     = () => import('../views/Tasks.vue');
const TasksNext = () => import('../views/TasksNext.vue');
const Files     = () => import('../views/Files.vue');
const Tables    = () => import('../views/TableList.vue');
const Search    = () => import('../views/Search.vue');
const Note      = () => import('../views/Note.vue');
const Media     = () => import('../views/Media.vue');
const Health    = () => import('../views/Health.vue');
const About     = () => import('../views/About.vue');


const routes: Array<RouteRecordRaw> = [
    {
        path: '/',
        name: 'Home',
        component: Home,
    },
    {
        path: '/calendar',
        name: 'Calendar',
        redirect: (to) => {
            const today = new Date();
            const yyyy = today.getFullYear().toString();
            const mm = String(today.getMonth() + 1).padStart(2, '0');
            const dd = String(today.getDate()).padStart(2, '0');

            return {
                name: 'CalendarWithDate',
                params: { type: 'month', year: yyyy, month: mm, day: dd },
            };
        },
        // Nested rather than a sibling so a link to `/calendar` stays active
        // once the redirect lands: RouterLink counts a link as active only
        // when its record is among the current route's matched records.
        children: [
            {
                path: ':type/:year/:month/:day',
                name: 'CalendarWithDate',
                component: Calendar,
            },
        ],
    },
    {
        path: '/tasks',
        name: 'Tasks',
        component: Tasks,
    },
    {
        path: '/tasks-next',
        name: 'TasksNext',
        redirect: to => {
            return {
                name: 'TasksNextWithParams',
                params: { selectedNodeId: '_', viewMode: openingViewMode() },
            };
        },
        // Nested for the same reason as the calendar's routes.
        children: [
            {
                path: ':selectedNodeId/descendants/:viewMode',
                name: 'TasksNextWithParams',
                component: TasksNext,
            },
            // A saved search the sidebar lists in place of all the tasks, named before the task
            // chosen in it, as a task is chosen from what the view lists.
            {
                path: 'views/:view/:selectedNodeId/descendants/:viewMode',
                name: 'TasksNextInView',
                component: TasksNext,
            },
            // The editor was a tab beside the list, and its addresses are in bookmarks and history.
            // They open the task's editor, over the list of what is under it.
            {
                path: ':selectedNodeId/selected/:viewMode',
                redirect: to => {
                    const { selectedNodeId, viewMode } = to.params;
                    // All tasks had an empty editor there, for a new task, and has none to open.
                    const empty = selectedNodeId === '_';
                    return {
                        name: 'TasksNextWithParams',
                        params: { selectedNodeId, viewMode },
                        query: empty ? to.query : { ...to.query, task: selectedNodeId },
                        hash: to.hash,
                    };
                },
            },
        ],
    },
    {
        path: '/create',
        name: 'Create',
        redirect: to => {
            // A query value may be an array or absent, and a typed address can name anything:
            // whatever cannot have a child the note tree would show starts a root note instead.
            const parent = typeof to.query.parent === 'string' && canHaveChildNote(to.query.parent)
                ? to.query.parent
                : null;
            const path = parent === null
                ? crypto.randomUUID() + '.md'
                : childNotePath(parent, crypto.randomUUID());
            return {
                name: 'Note',
                params: { path: path.split('/') },
                query: { mode: 'create', template: to.query.from },
            };
        },
    },
    {
        // A tab of the view, by the kind of file it lists, or every file for `/files` itself. One
        // record for all of them, so the sidebar's link to `/files` stays active on each tab.
        path: '/files/:kind(notes|tasks|media|templates|events|system|others)?',
        name: 'Files',
        component: Files,
    },
    {
        path: '/tables',
        name: 'Tables',
        component: Tables,
    },
    {
        path: '/search',
        name: 'Search',
        component: Search,
    },
    {
        path: '/note/:path*',
        name: 'Note',
        component: Note,
    },
    {
        path: '/media/:path*',
        name: 'Media',
        component: Media,
    },
    {
        path: '/health',
        name: 'Health',
        component: Health,
    },
    {
        path: '/config',
        name: 'Config',
        redirect: to => ({ name: 'Home', query: { ...to.query, config: '1' }, hash: to.hash }),
    },
    {
        path: '/about',
        name: 'About',
        // route level code-splitting
        // this generates a separate chunk (about.[hash].js) for this route
        // which is lazy-loaded when the route is visited.
        component: About,
    },
];

const router = createRouter({
    history: createWebHistory(import.meta.env.BASE_URL),
    routes,
    scrollBehavior(to, _from, savedPosition) {
        if (to.hash) {
            return { el: decodeURIComponent(to.hash) };
        }
        else if (savedPosition) {
            return savedPosition;
        } else {
            return { left: 0, top: 0 };
        }
    },
});

export default router;
