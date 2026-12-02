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
