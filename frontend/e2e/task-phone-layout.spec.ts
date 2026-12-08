import { expect, test, type Page } from '@playwright/test';
import { mockBackend, uuid } from './backend';

// A phone has no room for the tree beside the list of what is under the task chosen in it: each
// takes the whole screen, one at a time, and the tree is one of the view modes.

function task(title: string): string {
    return ['---', 'task:', '  status:', '    kind: todo', '---', '', `# ${title}`, ''].join('\n');
}

// Enough projects that the tree scrolls, each with a step under it.
const PROJECTS = 40;
const NOTES: Record<string, string> = {};
for (let project = 1; project <= PROJECTS; project += 1) {
    NOTES[`.tasks/${uuid(project)}.md`] = task(`Project ${project}`);
    NOTES[`.tasks/${uuid(project)}/${uuid(100 + project)}.md`] = task(`Step of project ${project}`);
}

const HEIGHT = 680;
const tree = (page: Page) => page.locator('.task-tree-container');
const list = (page: Page) => page.locator('.view-container');
const mode = (page: Page, name: string) => page.locator('.item-toolbar .v-btn-group').getByRole('button', { name, exact: true });
const row = (page: Page, title: string) => tree(page).getByRole('treeitem').filter({ has: page.getByText(title, { exact: true }) });

// How far down the tree is scrolled.
async function scrolled(page: Page): Promise<number> {
    return tree(page).locator('.v-treeview').evaluate((element) => element.scrollTop);
}

test.describe('on a phone', () => {
    test.use({ viewport: { width: 360, height: HEIGHT } });

    test('opens the tasks on the tree, down to the bottom of the screen', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/tree$/);
        await expect(row(page, 'Project 1')).toBeVisible();
        await expect(list(page)).toHaveCount(0);
        await expect(mode(page, 'Tree')).toHaveClass(/v-btn--active/);
        const box = (await tree(page).boundingBox())!;
        expect(box.width).toBeGreaterThan(340);
        expect(box.y + box.height).toBeGreaterThan(HEIGHT - 10);
        // The buttons choosing what is shown stand above it.
        const toolbar = (await page.locator('.item-toolbar').boundingBox())!;
        expect(toolbar.y + toolbar.height).toBeLessThanOrEqual(box.y);
    });

    test('shows the list of a task chosen in the tree in the tree\'s place, and the tree again on Back', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        await expect(row(page, 'Project 30')).toBeVisible();
        await tree(page).locator('.v-treeview').evaluate((element) => { element.scrollTop = 700; });
        await expect(row(page, 'Project 30')).toBeInViewport({ ratio: 1 });
        // Not Playwright's own click, which first scrolls the row to where it likes one, and
        // Firefox's likes it in the middle.
        await row(page, 'Project 30').dispatchEvent('click');
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(30)}/descendants/plan$`));
        await expect(tree(page)).toBeHidden();
        await expect(list(page).getByText('Step of project 30').first()).toBeVisible();
        const box = (await list(page).boundingBox())!;
        expect(box.y + box.height).toBeGreaterThan(HEIGHT - 10);

        await page.goBack();
        await expect(row(page, 'Project 30')).toBeVisible();
        await expect(list(page)).toHaveCount(0);
        // Where it was left, rather than at its top.
        expect(await scrolled(page)).toBe(700);
    });

    test('goes back to the tree a list was opened from by the tree\'s button', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        await row(page, 'Project 2').click();
        await expect(tree(page)).toBeHidden();
        await mode(page, 'Tree').click();
        await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/tree$/);
        await expect(row(page, 'Project 2')).toBeVisible();
        // Back through history rather than on from it: the list is still ahead.
        await page.goForward();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(2)}/descendants/plan$`));
    });

    test('shows the tree with the chosen task in sight from a list opened by its address', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto(`/tasks-next/${uuid(38)}/descendants/status`);
        await expect(list(page)).toBeVisible();
        await expect(tree(page)).toBeHidden();
        await mode(page, 'Tree').click();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(38)}/descendants/tree$`));
        await expect(row(page, 'Project 38')).toBeInViewport();
        await page.goBack();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(38)}/descendants/status$`));
    });

    test('opens a task chosen in the tree in the mode the list was last in', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next/_/descendants/status');
        await mode(page, 'Tree').click();
        await row(page, 'Project 3').click();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(3)}/descendants/status$`));
        await expect(mode(page, 'Status')).toHaveClass(/v-btn--active/);
    });

    test('opens the tasks in the mode they were last shown in', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        await mode(page, 'Schedule').click();
        await expect(page).toHaveURL(/\/descendants\/schedule$/);
        await page.goto('/tasks-next');
        await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/schedule$/);
        await mode(page, 'Tree').click();
        await expect(page).toHaveURL(/\/descendants\/tree$/);
        await page.goto('/tasks-next');
        await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/tree$/);
    });

    test('opens a task\'s editor over the tree, which is there when it closes', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        // A row's buttons are hidden until it is pointed at, where there is a pointer.
        await row(page, 'Project 4').hover();
        await row(page, 'Project 4').getByRole('button', { name: 'Edit task', exact: true }).click();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/_/descendants/tree\\?task=${uuid(4)}$`));
        await expect(page.locator('.v-dialog')).toBeVisible();
        await page.goBack();
        await expect(page.locator('.v-dialog')).toBeHidden();
        await expect(row(page, 'Project 4')).toBeVisible();
    });
});

test('a wider window draws the tree beside the list, whatever the address says of the tree', async ({ context, page }) => {
    await page.setViewportSize({ width: 1400, height: 800 });
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next');
    await expect(page).toHaveURL(/\/tasks-next\/_\/descendants\/plan$/);
    await mode(page, 'Status').click();
    await expect(page).toHaveURL(/\/descendants\/status$/);
    // An address taken on a phone.
    await page.goto(`/tasks-next/${uuid(5)}/descendants/tree`);
    await expect(row(page, 'Project 5')).toBeVisible();
    await expect(list(page)).toBeVisible();
    await expect(mode(page, 'Tree')).toHaveCount(0);
    await expect(mode(page, 'Status')).toHaveClass(/v-btn--active/);
    const treeBox = (await tree(page).boundingBox())!;
    const listBox = (await list(page).boundingBox())!;
    expect(treeBox.x + treeBox.width).toBeLessThanOrEqual(listBox.x);
});
