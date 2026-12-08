import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { mockBackend, uuid } from './backend';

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

function saved(page: Page): Locator {
    return page.locator('.saved-searches-pane');
}

function searchRow(page: Page, name: string): Locator {
    return saved(page).locator('.saved-search-row').filter({ has: page.locator('.v-list-item-title', { hasText: new RegExp(`^${name}$`) }) });
}

// A search as listed in the sidebar: its row, and the tasks it lists once open.
function search(page: Page, name: string): Locator {
    return saved(page).locator('.saved-search').filter({
        has: page.locator('.saved-search-row .v-list-item-title', { hasText: new RegExp(`^${name}$`) }),
    });
}

// The titles of the rows a search open in the sidebar draws, with where each task found lives.
function rows(page: Page, name: string): Locator {
    return search(page, name).locator('.saved-search-tasks [role="treeitem"] .v-list-item-title');
}

test('lists the saved searches above the tree, each opening on what it finds and where each lives', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next');
    await expect(saved(page).locator('.saved-search-row .v-list-item-title')).toHaveText(['Projects', '研究 / 今']);
    // The old project too: no status is hidden yet.
    await expect(saved(page).locator('.saved-search-count')).toHaveText(['3', '2']);

    await page.getByRole('button', { name: 'Show what Projects finds' }).click();
    // Each with where it lives, and the closed one folded away as the tree folds it.
    await expect(rows(page, 'Projects')).toHaveText([
        'Submit the paper My research › Progress estimation',
        'Conference talk Student research',
        'Show 1 closed',
    ]);
    await search(page, 'Projects').getByRole('treeitem', { name: /Conference talk/ }).locator('.v-list-item__prepend button').click();
    await expect(search(page, 'Projects').getByRole('treeitem', { name: /Book the hotel/ })).toBeVisible();

    // An area within an area is listed beside it, and not again under it.
    await page.getByRole('button', { name: 'Show what 研究 / 今 finds' }).click();
    await expect(rows(page, '研究 / 今')).toHaveText(['My research', 'Progress estimation My research']);
    await expect(search(page, '研究 / 今').getByRole('treeitem', { name: /^My research/ }).locator('.v-list-item__prepend button')).toHaveCount(0);

    // The statuses the tree hides, a search hides too.
    await page.getByRole('button', { name: 'Choose which statuses are shown' }).click();
    await page.locator('.v-overlay--active .v-list-item').filter({ has: page.getByText('Closed', { exact: true }) }).click();
    await page.keyboard.press('Escape');
    await expect(saved(page).locator('.saved-search-count')).toHaveText(['2', '2']);
    await expect(rows(page, 'Projects')).toHaveText([
        'Submit the paper My research › Progress estimation',
        'Conference talk Student research',
        'Book the hotel',
    ]);

    // What is open stays open on the next visit.
    await page.reload();
    await expect(rows(page, 'Projects').first()).toHaveText('Submit the paper My research › Progress estimation');
});

test('lists what a chosen search finds in the view, and keeps it chosen over the editor and another view', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await searchRow(page, 'Projects').click();
    await expect(page).toHaveURL(/\/tasks-next\/search:Projects\/descendants\/status$/);
    await expect(searchRow(page, 'Projects')).toHaveClass(/v-list-item--active/);
    await expect(page.locator('.app-bar-current')).toHaveText('Projects');
    const listed = page.locator('.status-view .task-list-item .title-text');
    await expect(listed).toHaveText(['Submit the paper', 'Conference talk', 'Book the hotel', 'Pack', 'Old project'], { useInnerText: true });

    await page.locator('.status-view .task-list-item', { hasText: 'Book the hotel' }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(page).toHaveURL(/\/tasks-next\/search:Projects\/descendants\/status\?task=/);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    await page.getByRole('button', { name: 'Eisenhower Matrix' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/search:Projects\/descendants\/eisenhower$/);

    // A name of any letters, a slash included, is kept in the address and read back from it.
    await searchRow(page, '研究 / 今').click();
    await expect(page.locator('.app-bar-current')).toHaveText('研究 / 今');
    await page.reload();
    await expect(page.locator('.app-bar-current')).toHaveText('研究 / 今');
    await expect(searchRow(page, '研究 / 今')).toHaveClass(/v-list-item--active/);

    await page.locator('.app-bar-ancestors').getByRole('link', { name: 'All tasks' }).click();
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/eisenhower$/);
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
    // Opened where it was saved, on what it finds.
    await expect(rows(page, '学会 trips')).toHaveText(['Conference talk Student research']);

    // Renamed while chosen, it stays chosen under its new name.
    await searchRow(page, '学会 trips').click();
    await expect.poll(() => decodeURIComponent(page.url())).toMatch(/\/tasks-next\/search:学会 trips\/descendants\/status$/);
    await page.getByRole('button', { name: 'Edit 学会 trips' }).click();
    await expect(name).toHaveValue('学会 trips');
    await name.fill('出張');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes.at(-1)?.content).toBe(SETTINGS + '    - name: 出張\n      query: "#trip"\n');
    await expect.poll(() => decodeURIComponent(page.url())).toMatch(/\/tasks-next\/search:出張\/descendants\/status$/);
    await expect(page.locator('.app-bar-current')).toHaveText('出張');
    await expect(rows(page, '出張')).toHaveText(['Conference talk Student research']);

    // Deleted only once asked again, and while chosen, leaving all the tasks listed.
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
    await expect(saved(page).locator('.saved-search-row .v-list-item-title')).toHaveText(['Projects', '研究 / 今', '出張']);
    await page.getByRole('button', { name: 'Edit 出張' }).click();
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await expect(dialog.getByText('Delete the saved search “出張”?')).toBeVisible();
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes.at(-1)?.content).toBe(SETTINGS);
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/status$/);
    await expect(saved(page).locator('.saved-search-row .v-list-item-title')).toHaveText(['Projects', '研究 / 今']);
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
