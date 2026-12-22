import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

function note(title: string, { status = 'todo', tags }: { status?: string; tags?: string[] } = {}): string {
    return [
        '---',
        ...(tags === undefined ? [] : [`tags: [${tags.join(', ')}]`]),
        'task:',
        '  status:',
        `    kind: ${status}`,
        '---',
        '',
        `# ${title}`,
        '',
    ].join('\n');
}

const RESEARCH = uuid(1);
const PROGRESS = uuid(2);
const STUDENT = uuid(4);
const TALK = uuid(5);

const SETTINGS = [
    'default_lead_time: 7d',
    'saved_searches:',
    '    - name: Projects',
    '      query: "#project"',
    '    - name: 研究 / 今',
    '      query: "#area"',
    '',
].join('\n');

// My research holds a theme of its own, and a student's research a talk with its trip: an area
// within an area, and a project under each.
const NOTES = {
    [`.tasks/${RESEARCH}.md`]: note('My research', { tags: ['area'] }),
    [`.tasks/${RESEARCH}/${PROGRESS}.md`]: note('Progress estimation', { tags: ['area'] }),
    [`.tasks/${RESEARCH}/${PROGRESS}/${uuid(3)}.md`]: note('Submit the paper', { tags: ['project'] }),
    [`.tasks/${STUDENT}.md`]: note('Student research'),
    [`.tasks/${STUDENT}/${TALK}.md`]: note('Conference talk', { tags: ['project', 'trip'] }),
    [`.tasks/${STUDENT}/${TALK}/${uuid(6)}.md`]: note('Book the hotel'),
    [`.tasks/${STUDENT}/${TALK}/${uuid(7)}.md`]: note('Pack', { status: 'done' }),
    [`.tasks/${uuid(8)}.md`]: note('Old project', { status: 'done', tags: ['project'] }),
    [`.tasks/${uuid(9)}.md`]: note('Water the plants'),
    '.mory/tasks.yaml': SETTINGS,
};

function tree(page: Page): Locator {
    return page.locator('.task-tree-container');
}

// The titles of the rows the sidebar draws, with where each task a search found lives.
function rows(page: Page): Locator {
    return tree(page).getByRole('treeitem').locator('.v-list-item-title');
}

// The picker of the view the sidebar lists, drawing the one chosen. Its field, not the combobox
// in it, takes a click, as Vuetify lays the selection drawn over the combobox.
function picker(page: Page): Locator {
    return tree(page).locator('.v-select').filter({ has: page.getByRole('combobox', { name: 'View' }) });
}

// The views the picker offers, each with how many tasks it finds, once it is open.
function choices(page: Page): Locator {
    return page.locator('.v-overlay--active .v-list-item');
}

// The saved search the address names for the sidebar, if any, as a bookmark would keep it.
function viewOf(page: Page): string | null {
    const segment = /^\/tasks-next\/views\/([^/]+)\//.exec(new URL(page.url()).pathname)?.[1];
    return segment === undefined ? null : decodeURIComponent(segment);
}

async function choose(page: Page, name: string): Promise<void> {
    await picker(page).click();
    await choices(page).filter({ has: page.locator('.v-list-item-title', { hasText: new RegExp(`^${name}$`) }) }).click();
}

test('lists all the tasks or what one saved search finds, each found with where it lives', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await expect(picker(page)).toContainText('All tasks');
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants', 'Show 1 closed']);
    await picker(page).click();
    // The old project too: no status is hidden yet.
    await expect(choices(page)).toHaveText(['All tasks', 'Projects3', '研究 / 今2']);
    await choices(page).filter({ hasText: 'Projects' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/status$/);

    // Each with where it lives, and the closed one folded away as the tree folds it.
    await expect(rows(page)).toHaveText([
        'Submit the paper My research › Progress estimation',
        'Conference talk Student research',
        'Show 1 closed',
    ]);
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).locator('.v-list-item__prepend button').click();
    await expect(tree(page).getByRole('treeitem', { name: /Book the hotel/ })).toBeVisible();

    // An area within an area is listed beside it, and not again under it.
    await choose(page, '研究 / 今');
    await expect(rows(page)).toHaveText(['My research', 'Progress estimation My research']);
    await expect(tree(page).getByRole('treeitem', { name: /^My research/ }).locator('.v-list-item__prepend button')).toHaveCount(0);

    // The statuses the tree hides, a search hides too.
    await page.getByRole('button', { name: 'Choose which statuses are shown' }).click();
    await page.locator('.v-overlay--active .v-list-item').filter({ has: page.getByText('Closed', { exact: true }) }).click();
    await page.keyboard.press('Escape');
    await choose(page, 'Projects');
    await expect(rows(page)).toHaveText([
        'Submit the paper My research › Progress estimation',
        'Conference talk Student research',
        'Book the hotel',
    ]);
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Projects2', '研究 / 今2']);
    await page.keyboard.press('Escape');

    // Words typed search what the view lists.
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('hotel');
    await expect(rows(page)).toHaveText(['Conference talk Student research', 'Book the hotel']);
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('');
    await expect(rows(page)).toHaveText([
        'Submit the paper My research › Progress estimation',
        'Conference talk Student research',
        'Book the hotel',
    ]);
    // A tag left out there leaves out a task found under one carrying it, which the view draws
    // nowhere above it, as it would leave it out of all the tasks.
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('-#area');
    await expect(rows(page)).toHaveText(['Conference talk Student research', 'Book the hotel']);
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('');

    await choose(page, 'All tasks');
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/status$/);
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants']);
});

test('lists what a chosen search finds beside it, and keeps it chosen for a task it lists', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const add = page.getByRole('button', { name: 'Add', exact: true });
    const quickAdd = page.getByRole('button', { name: 'Quick add' });
    await expect(add).toBeEnabled();
    await choose(page, 'Projects');
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');
    // No task to add under, as the search is no place in the tree.
    await expect(add).toBeDisabled();
    await expect(quickAdd).toBeDisabled();
    const listed = page.locator('.status-view .task-list-item .title-text');
    await expect(listed).toHaveText(['Submit the paper', 'Conference talk', 'Book the hotel', 'Pack', 'Old project'], { useInnerText: true });

    await page.locator('.status-view .task-list-item', { hasText: 'Book the hotel' }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/status\?task=/);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    await page.getByRole('button', { name: 'Eisenhower Matrix' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/eisenhower$/);

    // A task it lists is chosen in it, and it stays chosen for the sidebar, on the next visit too.
    // The path starts from it, at the task it found, as the sidebar draws them.
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).locator('.v-list-item__prepend button').click();
    await tree(page).getByRole('treeitem', { name: /Book the hotel/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${uuid(6)}/descendants/eisenhower$`));
    await expect(picker(page)).toContainText('Projects');
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*›\s*Conference talk\s*$/);
    await expect(add).toBeEnabled();
    await expect(quickAdd).toBeEnabled();
    await page.reload();
    await expect(picker(page)).toContainText('Projects');
    await expect(rows(page).first()).toHaveText('Submit the paper My research › Progress estimation');
    await page.locator('.app-bar-ancestors').getByRole('link', { name: 'Projects' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/eisenhower$/);
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');

    // A task an address names a search with that does not list it, as a link kept after the task
    // left it, is shown among all the tasks, and the address no longer names the search, once the
    // searches are read, as until then none lists anything. One opened from elsewhere, naming none,
    // is shown among them too.
    async function read(): Promise<void> {
        await picker(page).click();
        await expect(choices(page)).toHaveText(['All tasks', 'Projects3', '研究 / 今2']);
        await page.keyboard.press('Escape');
    }
    await page.goto(`/tasks-next/views/Projects/${uuid(9)}/descendants/eisenhower`);
    await read();
    await expect(picker(page)).toContainText('All tasks');
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(9)}/descendants/eisenhower$`));
    await page.goto(`/tasks-next/${TALK}/descendants/eisenhower`);
    await read();
    await expect(picker(page)).toContainText('All tasks');

    // A name of any letters, a slash included, is kept in the address and read back from it.
    await choose(page, '研究 / 今');
    await expect(page.locator('.app-bar-current')).toHaveText('研究 / 今');
    await expect.poll(() => viewOf(page)).toBe('研究 / 今');
    await page.reload();
    await expect(page.locator('.app-bar-current')).toHaveText('研究 / 今');
    await expect(picker(page)).toContainText('研究 / 今');

    // Beside all the tasks rather than under them, so the path does not start from them.
    await expect(page.locator('.app-bar-ancestors')).toHaveCount(0);
    await choose(page, 'All tasks');
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/eisenhower$/);
    await expect(page.locator('.app-bar-current')).toHaveText('All tasks');
});

// The Plan view adds a task under the task its list is of, as Add does, so a saved search with no
// task chosen in it has no place for one: the top of the tree is not where it lists anything.
test('adds a task from the Plan view in a search only under a task chosen in it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/plan');
    const plan = page.locator('.plan-view');
    await expect(plan.getByRole('textbox', { name: 'Add a task', exact: true })).toBeEnabled();

    await choose(page, 'Projects');
    await expect(page.getByRole('button', { name: 'Add', exact: true })).toBeDisabled();
    await expect(plan.getByRole('textbox', { name: 'Choose a task to add under' })).toBeDisabled();

    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).click();
    const field = plan.getByRole('textbox', { name: 'Add a task under Conference talk' });
    await expect(field).toBeEnabled();
    await field.fill('Book the flight');
    await field.press('Enter');
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${STUDENT}/${TALK}/`))]);
});

// Not the tasks above the one it lists the task under, which it may list as well: opening one of
// them would draw what else it holds.
test('opens a search down to the task chosen from where it lists the task', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, [`.tasks/${RESEARCH}/${uuid(10)}.md`]: note('Read the literature') });
    await page.goto('/tasks-next/_/descendants/status');
    await choose(page, '研究 / 今');
    await tree(page).getByRole('treeitem', { name: /^Progress estimation/ }).locator('.v-list-item__prepend button').click();
    await tree(page).getByRole('treeitem', { name: /Submit the paper/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/[^/]+/${uuid(3)}/descendants/status$`));
    expect(viewOf(page)).toBe('研究 / 今');
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*研究 \/ 今\s*›\s*Progress estimation\s*$/);
    await expect(rows(page)).toHaveText(['My research', 'Progress estimation My research', 'Submit the paper']);

    // Opened afresh, once the searches are read.
    await page.reload();
    await expect(picker(page)).toContainText('研究 / 今');
    await expect(rows(page)).toHaveText(['My research', 'Progress estimation My research', 'Submit the paper']);
});

// The listing may be in before the view opens on a task, as over a slow connection, and the searches
// not read yet: the search is opened down to the task once they are, and only from where it lists
// the task, as when the view opened first.
test('opens a search down to the task chosen once the searches are read, the listing in before the view', async ({ context, page }) => {
    await mockBackend(context, {
        ...NOTES,
        [`.tasks/${RESEARCH}/${uuid(10)}.md`]: note('Read the literature'),
        'Reading list.md': '# Reading list\n',
    });
    let release!: () => void;
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}notes/.mory/tasks.yaml`, async (route) => {
        await released;
        await route.fallback();
    });
    let load!: () => void;
    const loaded = new Promise<void>((resolve) => {
        load = resolve;
    });
    // The view's module, from the dev server or from a build.
    await page.route(/\/(?:src\/views\/TasksNext\.vue|assets\/TasksNext-[\w-]+\.js)$/, async (route) => {
        await loaded;
        await route.fallback();
    });
    // Only until the address is taken: over the dev server, as CI serves the app, Firefox does not
    // call the page loaded while the view's module is held.
    await page.goto(`/tasks-next/views/${encodeURIComponent('研究 / 今')}/${uuid(3)}/descendants/status`, { waitUntil: 'commit' });
    // The sidebar's notes say the listing is in.
    await expect(page.getByText('Reading list')).toBeVisible();
    load();
    await expect(picker(page)).toContainText('研究 / 今');
    release();
    await expect(rows(page)).toHaveText(['My research', 'Progress estimation My research', 'Submit the paper']);
});

// The view opens on a task chosen already, as Back from another view brings it back, with the
// listing in and moried saying nothing has changed since, which keeps the listing as it is: the tree
// is opened down to the task all the same, among all the tasks and in a search.
for (const [view, address] of [['All tasks', `/tasks-next/${uuid(6)}/descendants/status`], ['Projects', `/tasks-next/views/Projects/${uuid(6)}/descendants/status`]] as const) {
    test(`opens the tree down to the task chosen when the view opens on it, in ${view}`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        // As moried answers a listing asked for since the commit it lists, rather than every file
        // again as the mock does.
        await page.route((url) => url.pathname === '/api/v2/entries' && url.searchParams.has('since'), async (route) => {
            const since = new URL(route.request().url()).searchParams.get('since');
            await route.fulfill({ json: { kind: 'delta', commit: since, head: since, base: since, changed: [], deleted: [] } });
        });
        await page.goto(address);
        await expect(picker(page)).toContainText(view);
        const chosen = tree(page).getByRole('treeitem', { name: /Book the hotel/ });
        await expect(chosen).toBeVisible();

        await page.getByRole('link', { name: 'Home' }).first().click();
        await expect(page).toHaveURL(/\/$/);
        await page.goBack();
        await expect(picker(page)).toContainText(view);
        await expect(chosen).toBeVisible();
    });
}

// Saving a search reads the settings again as of no commit, as the listing has moved since, and
// they are read as of none until it is synced after it, or for as long as that sync fails, with the
// searches in hand all the same: a task chosen in a search meanwhile, as Back chooses it, is opened
// down to as ever.
test('opens a search down to the task chosen after a search is saved, before the listing is synced', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/views/Projects/${uuid(6)}/descendants/status`);
    const chosen = tree(page).getByRole('treeitem', { name: /Book the hotel/ });
    await expect(chosen).toBeVisible();
    // Closed, so that choosing the task again has the branch to open.
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).locator('.v-list-item__prepend button').click();
    await expect(chosen).toBeHidden();

    await page.getByRole('textbox', { name: 'Search tasks' }).fill('#trip');
    const save = page.getByRole('button', { name: 'Save this search' });
    await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
    await save.click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'Name' }).fill('Trips');
    // The sync after the save fails, and every one after it, so the listing stays behind it.
    await page.route((url) => url.pathname === '/api/v2/entries', (route) => route.abort());
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Trips\/_\/descendants\/status$/);
    // Once read again, as of no commit.
    await expect.poll(() => page.evaluate(() => {
        const app = (document.querySelector('#app') as unknown as { __vue_app__: SettingsApp }).__vue_app__;
        return app.config.globalProperties.$pinia._s.get('task-settings')?.readAt;
    })).toBeNull();

    await page.goBack();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${uuid(6)}/descendants/status$`));
    await expect(chosen).toBeVisible();
});

// Every search would seem to find nothing until the searches are read; one the address names that
// is not saved, as one deleted or renamed elsewhere, is said not to be once they are.
test('says what a search finds only once the searches are read', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    let release!: () => void;
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}notes/.mory/tasks.yaml`, async (route) => {
        await released;
        await route.fallback();
    });
    await page.goto('/tasks-next/views/Projects/_/descendants/status');
    // Named from the address meanwhile.
    await expect(picker(page)).toContainText('Projects');
    await expect(tree(page)).not.toContainText('No tasks found.');
    release();
    await expect(rows(page)).toHaveText(['Submit the paper My research › Progress estimation', 'Conference talk Student research', 'Show 1 closed']);

    await page.goto('/tasks-next/views/Gone/_/descendants/status');
    await expect(tree(page)).toContainText('No search is saved as “Gone”.');
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Projects3', '研究 / 今2', 'Gone']);
});

// What was under it went with it, and the search it was chosen in lists what is left.
test('deletes the task chosen in a search, and lists the search', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await choose(page, 'Projects');
    await tree(page).getByRole('treeitem', { name: /Submit the paper/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${uuid(3)}/descendants/status$`));
    await page.locator('.item-toolbar').getByTitle('Edit', { exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${RESEARCH}/${PROGRESS}/${uuid(3)}.md`]);
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/status$/);
    await expect(picker(page)).toContainText('Projects');
    await expect(rows(page)).toHaveText(['Conference talk Student research', 'Show 1 closed']);
});

// The address names the view, so Back and Forward go through the views chosen, and a bookmark or
// another tab lists the one it names, a task chosen in it or none, whatever this tab lists.
test('keeps the view chosen in the address, for Back, Forward and another tab', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await choose(page, 'Projects');
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${TALK}/descendants/status$`));
    await choose(page, '研究 / 今');
    await expect(page.locator('.app-bar-current')).toHaveText('研究 / 今');

    await page.goBack();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${TALK}/descendants/status$`));
    await expect(picker(page)).toContainText('Projects');
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*$/);
    await page.goBack();
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');
    await page.goBack();
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/status$/);
    await expect(picker(page)).toContainText('All tasks');
    await page.goForward();
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');

    const other = await context.newPage();
    await other.goto(`/tasks-next/views/Projects/${TALK}/descendants/status`);
    await expect(picker(other)).toContainText('Projects');
    await expect(other.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*$/);
    await expect(rows(other)).toHaveText(['Submit the paper My research › Progress estimation', 'Conference talk Student research', 'Show 1 closed']);
    await choose(other, 'All tasks');
    await expect(other.locator('.app-bar-current')).toHaveText('All tasks');
    await page.bringToFront();
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');
    await expect(picker(page)).toContainText('Projects');
});

// A saved search's view has an address of its own, apart from all the tasks', and the task view
// stays open from one to the other: an edit left unsaved is kept from Back in either, whichever
// the view was opened in.
for (const [start, next] of [['All tasks', 'Projects'], ['Projects', 'All tasks']] as const) {
    test(`keeps an unsaved edit open on Back in ${next}, chosen after ${start}`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto(start === 'All tasks' ? '/tasks-next/_/descendants/status' : '/tasks-next/views/Projects/_/descendants/status');
        await expect(picker(page)).toContainText(start);
        await choose(page, next);
        await expect(page.locator('.app-bar-current')).toHaveText(next);
        await page.locator('.status-view .task-list-item').filter({ has: page.locator('.title-text', { hasText: 'Conference talk' }) }).click();
        const title = page.getByRole('dialog').getByRole('textbox', { name: 'Title', exact: true });
        await expect(title).toHaveValue('Conference talk');
        await title.fill('Conference talk draft');

        await page.evaluate(() => history.back());
        await page.waitForTimeout(1000);
        await expect(page).toHaveURL(new RegExp(`\\?task=${TALK}$`));
        await expect(title).toHaveValue('Conference talk draft');
    });
}

// What is open under a finished project is still to be done, and is seen where it is: among all the
// tasks, and in a search finding the project.
test('keeps a task found of a status hidden for what is under it, dimmed, as all the tasks keep one', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, [`.tasks/${uuid(8)}/${uuid(10)}.md`]: note('Send the receipts') });
    await page.goto('/tasks-next/_/descendants/status');
    await page.getByRole('button', { name: 'Choose which statuses are shown' }).click();
    await page.locator('.v-overlay--active .v-list-item').filter({ has: page.getByText('Closed', { exact: true }) }).click();
    await page.keyboard.press('Escape');
    const old = tree(page).getByRole('treeitem', { name: /^Old project/ }).locator('.v-list-item-title span').first();
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants', 'Old project']);
    await expect(old).toHaveClass(/text-medium-emphasis/);

    // Kept, but not counted among what the search finds.
    await choose(page, 'Projects');
    await expect(rows(page)).toHaveText(['Submit the paper My research › Progress estimation', 'Conference talk Student research', 'Old project']);
    await expect(old).toHaveClass(/text-medium-emphasis/);
    await tree(page).getByRole('treeitem', { name: /^Old project/ }).locator('.v-list-item__prepend button').click();
    await expect(tree(page).getByRole('treeitem', { name: /Send the receipts/ })).toBeVisible();
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Projects2', '研究 / 今2']);
});

// All the tasks keep a task chosen once its status is hidden, as when it is finished, though the
// tree no longer draws it; so does a search that finds it, rather than leave for all the tasks.
test('keeps a task chosen in a search there once its status is hidden, as all the tasks keep one', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await choose(page, 'Projects');
    const paper = tree(page).getByRole('treeitem', { name: /Submit the paper/ });
    await paper.click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${uuid(3)}/descendants/status$`));
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*$/);

    await page.getByRole('button', { name: 'Choose which statuses are shown' }).click();
    await page.locator('.v-overlay--active .v-list-item').filter({ has: page.getByText('To do', { exact: true }) }).click();
    await page.keyboard.press('Escape');
    await expect(paper).toHaveCount(0);
    await expect(picker(page)).toContainText('Projects');
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*$/);
    await expect(page.locator('.app-bar-current')).toHaveText('Submit the paper');

    // Opened afresh, once the searches are read.
    await page.reload();
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Projects1', '研究 / 今0']);
    await page.keyboard.press('Escape');
    await expect(picker(page)).toContainText('Projects');
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${uuid(3)}/descendants/status$`));
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Projects\s*$/);
});

// The list beside the sidebar holds every task among all the tasks whatever statuses the tree hides,
// and what a search finds in it: a finished project is listed, as Done, whether or not anything is
// left open under it.
test('lists beside a search what it finds of a status the tree hides, as all the tasks list one', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await page.getByRole('button', { name: 'Choose which statuses are shown' }).click();
    await page.locator('.v-overlay--active .v-list-item').filter({ has: page.getByText('Closed', { exact: true }) }).click();
    await page.keyboard.press('Escape');
    const listed = page.locator('.status-view .task-list-item .title-text');
    await expect(listed.filter({ hasText: 'Old project' })).toHaveCount(1);

    await choose(page, 'Projects');
    await expect(rows(page)).toHaveText(['Submit the paper My research › Progress estimation', 'Conference talk Student research']);
    await expect(listed).toHaveText(['Submit the paper', 'Conference talk', 'Book the hotel', 'Pack', 'Old project'], { useInnerText: true });
});

// A search only leaving tags out, and one finding tasks with tags left out.
const LEAVING_OUT = {
    ...NOTES,
    '.mory/tasks.yaml': [
        'saved_searches:',
        '    - name: Outside projects',
        '      query: "-#project"',
        '    - name: Areas without projects',
        '      query: "#area -#project"',
        '',
    ].join('\n'),
};

test('lists the tasks a tag left out leaves, in the sidebar and beside it alike', async ({ context, page }) => {
    await mockBackend(context, LEAVING_OUT);
    await page.goto('/tasks-next/_/descendants/status');
    const listed = page.locator('.status-view .task-list-item .title-text');

    // The tree as it stands, less each project and all under it, and nothing on its own.
    await choose(page, 'Outside projects');
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants']);
    await expect(listed).toHaveText(['My research', 'Progress estimation', 'Student research', 'Water the plants'], { useInnerText: true });

    // A task chosen in it lists what is under it less the same.
    await tree(page).getByRole('treeitem', { name: /Student research/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/[^/]+/${STUDENT}/descendants/status$`));
    expect(viewOf(page)).toBe('Outside projects');
    await expect(picker(page)).toContainText('Outside projects');
    await expect(listed).toHaveCount(0);

    // One deeper in it, as a link naming the search gives it, is listed in it too, its path running
    // from the search down the tree as it stands, as the sidebar draws it, once the searches are
    // read.
    await page.goto(`/tasks-next/views/Outside%20projects/${PROGRESS}/descendants/status`);
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Outside projects3', 'Areas without projects2']);
    await page.keyboard.press('Escape');
    await expect(picker(page)).toContainText('Outside projects');
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*Outside projects\s*›\s*My research\s*$/);
    await expect(listed).toHaveCount(0);

    // One it leaves out, as a link naming the search gives it, is shown among all the tasks, and
    // the address no longer names the search, once the searches are read.
    await page.goto(`/tasks-next/views/Outside%20projects/${uuid(6)}/descendants/status`);
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Outside projects3', 'Areas without projects2']);
    // A search leaving tags out alone finds no task, and counts those at its top.
    await expect(choices(page).locator('.tree-view-count')).toHaveCount(2);
    await expect(choices(page).locator('.tree-view-count').first()).toHaveAttribute('title', '3 tasks at the top');
    await expect(choices(page).locator('.tree-view-count').last()).toHaveAttribute('title', '2 tasks found');
    await page.keyboard.press('Escape');
    await expect(picker(page)).toContainText('All tasks');
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(6)}/descendants/status$`));

    // The areas found, each without the projects under it.
    await choose(page, 'Areas without projects');
    await expect(rows(page)).toHaveText(['My research', 'Progress estimation My research']);
    await expect(listed).toHaveText(['My research', 'Progress estimation'], { useInnerText: true });
});

// A search only leaving tags out is all the tasks less those branches, whatever statuses the tree
// hides: beside the sidebar it lists what all the tasks list less them, and a task chosen in it of a
// status the tree hides stays chosen in it, as it does among all the tasks.
test('lists what all the tasks list less a tag left out, whatever statuses the tree hides', async ({ context, page }) => {
    const passport = uuid(11);
    await mockBackend(context, { ...LEAVING_OUT, [`.tasks/${passport}.md`]: note('Renew the passport', { status: 'done' }) });
    await page.addInitScript(() => {
        localStorage.setItem('task-tree-hidden-statuses', JSON.stringify(['done', 'canceled']));
    });
    await page.goto('/tasks-next/views/Outside%20projects/_/descendants/status');
    const listed = page.locator('.status-view .task-list-item .title-text');
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants']);
    await expect(listed).toHaveText(
        ['My research', 'Progress estimation', 'Student research', 'Water the plants', 'Renew the passport'],
        { useInnerText: true },
    );

    // Once the searches are read, as a task it leaves out is shown among all the tasks.
    await page.goto(`/tasks-next/views/Outside%20projects/${passport}/descendants/status`);
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Outside projects3', 'Areas without projects2']);
    await page.keyboard.press('Escape');
    await expect(picker(page)).toContainText('Outside projects');
    await expect(page.locator('.app-bar-current')).toHaveText('Renew the passport');
    expect(viewOf(page)).toBe('Outside projects');
});

// A search only leaving tags out lists the tree as it stands less those branches, so its top is the
// tree's, and a task added there is listed at it, as among all the tasks. The top of the tree is no
// place in one finding tasks.
test('adds at the top of a search only leaving tags out, and not of one finding tasks', async ({ context, page }) => {
    const repository = await mockBackend(context, LEAVING_OUT);
    await page.goto('/tasks-next/views/Outside%20projects/_/descendants/status');
    const add = page.getByRole('button', { name: 'Add', exact: true });
    const quickAdd = page.getByRole('button', { name: 'Quick add' });
    await expect(rows(page)).toHaveText(['My research', 'Student research', 'Water the plants']);
    await expect(quickAdd).toBeEnabled();
    await add.click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'Title', exact: true }).fill('Call the dentist');
    await dialog.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.writes.filter((write) => /^\.tasks\/[^/]+\.md$/.test(write.path)).length).toBe(1);
    await expect(tree(page).getByRole('treeitem', { name: /^Call the dentist/ })).toBeVisible();
    await expect(picker(page)).toContainText('Outside projects');

    await choose(page, 'Areas without projects');
    await expect(add).toBeDisabled();
    await expect(quickAdd).toBeDisabled();
});

// A task chosen in a search and given a tag it leaves out is no longer listed there, and is shown
// among all the tasks, as one a link names the search with after it has left it, its editor open
// for the next change.
test('shows a task given a tag its search leaves out among all the tasks, its editor open', async ({ context, page }) => {
    const repository = await mockBackend(context, LEAVING_OUT);
    await page.goto(`/tasks-next/views/Outside%20projects/${STUDENT}/descendants/status`);
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Outside projects3', 'Areas without projects2']);
    await page.keyboard.press('Escape');
    await expect(picker(page)).toContainText('Outside projects');
    await page.locator('.item-view .v-toolbar').getByRole('link', { name: 'Edit', exact: true }).click();
    const dialog = page.getByRole('dialog');
    const title = dialog.getByRole('textbox', { name: 'Title', exact: true });
    await expect(title).toHaveValue('Student research');
    expect(viewOf(page)).toBe('Outside projects');

    await dialog.getByRole('combobox', { name: 'Tags' }).click();
    await page.keyboard.type('project');
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toMatch(/^tags:\n\s*- project$/m);
    await expect(picker(page)).toContainText('All tasks');
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${STUDENT}/descendants/status\\?task=${STUDENT}$`));
    await expect(title).toHaveValue('Student research');
});

test('saves the search typed under a name, and changes and deletes it, in the file as written', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const save = page.getByRole('button', { name: 'Save this search' });
    // A disabled v-icon-btn says so by its class alone.
    await expect(save).toHaveClass(/v-icon-btn--disabled/);
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('#trip');
    await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
    await save.click();

    const dialog = page.getByRole('dialog');
    const name = dialog.getByRole('textbox', { name: 'Name' });
    await expect(name).toBeFocused();
    await expect(dialog.getByRole('textbox', { name: 'Search for' })).toHaveValue('#trip');
    // A name another search has is refused before anything is written.
    await name.fill('Projects');
    await expect(dialog.getByText('Another search is saved under this name.')).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Save' })).toBeDisabled();
    await name.fill('学会 trips');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes.at(-1)).toEqual({
        path: '.mory/tasks.yaml',
        content: SETTINGS + '    - name: 学会 trips\n      query: "#trip"\n',
    });
    // Chosen where it was saved, on what it finds, and the field emptied, as the search holds its
    // words now.
    await expect(page).toHaveURL(/\/tasks-next\/views\/[^/]+\/_\/descendants\/status$/);
    expect(viewOf(page)).toBe('学会 trips');
    await expect(picker(page)).toContainText('学会 trips');
    await expect(page.getByRole('textbox', { name: 'Search tasks' })).toHaveValue('');
    await expect(rows(page)).toHaveText(['Conference talk Student research']);

    // Renamed while chosen, with a task chosen in it, it stays chosen under its new name.
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/[^/]+/${TALK}/descendants/status$`));
    await page.getByRole('button', { name: 'Edit 学会 trips' }).click();
    await expect(name).toHaveValue('学会 trips');
    await name.fill('出張');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes.at(-1)?.content).toBe(SETTINGS + '    - name: 出張\n      query: "#trip"\n');
    await expect.poll(() => viewOf(page)).toBe('出張');
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/[^/]+/${TALK}/descendants/status$`));
    await expect(page.locator('.app-bar-ancestors')).toHaveText(/^\s*出張\s*$/);
    await expect(picker(page)).toContainText('出張');
    await expect(rows(page)).toHaveText(['Conference talk Student research']);

    // Deleted only once asked again, and while chosen, leaving all the tasks listed, and the task
    // chosen in it chosen among them.
    const writes = repository.writes.length;
    await page.getByRole('button', { name: 'Edit 出張' }).click();
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await expect(dialog.getByText('Delete the saved search “出張”?')).toBeVisible();
    // Kept, it is back to be edited; let go, it is as it was.
    await dialog.getByRole('button', { name: 'Keep it' }).click();
    await expect(dialog.getByRole('button', { name: 'Save' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    expect(repository.writes).toHaveLength(writes);
    await expect(picker(page)).toContainText('出張');
    await expect(rows(page)).toHaveText(['Conference talk Student research']);
    await page.getByRole('button', { name: 'Edit 出張' }).click();
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await expect(dialog.getByText('Delete the saved search “出張”?')).toBeVisible();
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes.at(-1)?.content).toBe(SETTINGS);
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${TALK}/descendants/status$`));
    await expect(picker(page)).toContainText('All tasks');
    await picker(page).click();
    await expect(choices(page)).toHaveText(['All tasks', 'Projects3', '研究 / 今2']);
});

// A search saved here is read back as any other: an address kept from before it was renamed, as in
// the history, names one no longer saved, and is said to, or shown among all the tasks with a task
// chosen in it, at once rather than at the next sync.
test('says a search renamed here is no longer saved under its old name', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/views/Projects/_/descendants/status');
    await expect(rows(page)).toHaveText(['Submit the paper My research › Progress estimation', 'Conference talk Student research', 'Show 1 closed']);
    await page.getByRole('button', { name: 'Eisenhower Matrix' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/eisenhower$/);
    await tree(page).getByRole('treeitem', { name: /Conference talk/ }).click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/views/Projects/${TALK}/descendants/eisenhower$`));
    await page.goBack();
    await page.goBack();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/status$/);

    await page.getByRole('button', { name: 'Edit Projects' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'Name' }).fill('Projects under way');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toBeHidden();
    await expect.poll(() => viewOf(page)).toBe('Projects under way');

    await page.goForward();
    await expect(page).toHaveURL(/\/tasks-next\/views\/Projects\/_\/descendants\/eisenhower$/);
    await expect(tree(page)).toContainText('No search is saved as “Projects”.');
    await page.goForward();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${TALK}/descendants/eisenhower$`));
    await expect(picker(page)).toContainText('All tasks');
});

// Signed out, no view is drawn, and the app bar names the route instead: a saved search's view is
// the tasks', as all the tasks' is.
test('names a saved search\'s view as the tasks\' in the app bar while signed out', async ({ context, page }) => {
    // No token is held, and whatever is asked of moried is answered as without one.
    await context.route(`${API_URL}**`, (route) => route.fulfill({ status: 401, json: {} }));
    for (const address of ['/tasks-next/_/descendants/status', '/tasks-next/views/Projects/_/descendants/status']) {
        await page.goto(address);
        await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
        await expect(page.locator('.v-app-bar .v-toolbar-title')).toHaveText('TasksNext');
    }
});

test('says why a search was not saved, and keeps what was typed', async ({ context, page }) => {
    // Written by hand in a shape the settings cannot be edited in.
    await mockBackend(context, { ...NOTES, '.mory/tasks.yaml': 'tasks:\n    backlog: []\n' });
    await page.goto('/tasks-next');
    await page.getByRole('textbox', { name: 'Search tasks' }).fill('#project');
    await page.getByRole('button', { name: 'Save this search' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'Name' }).fill('Projects');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog.locator('.v-alert')).toContainText('legacy task data');
    await expect(dialog.getByRole('textbox', { name: 'Name' })).toHaveValue('Projects');
});

// The app as a test reaches into the task settings it holds.
interface SettingsApp {
    config: { globalProperties: { $pinia: { _s: Map<string, { readAt: string | null }> } } };
}
