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
        await expect(list(page)).toBeHidden();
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
        await expect(list(page)).toBeHidden();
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

    // As beside the tree, where the list stays as it is when another task is chosen.
    test('keeps the list as it was left when another task is chosen in the tree', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/tasks-next');
        await row(page, 'Project 1').click();
        const range = list(page).locator('.plan-range');
        await expect(range).toBeVisible();
        const thisWeek = (await range.textContent())!;
        await list(page).getByTitle('Next week', { exact: true }).click();
        await expect(range).not.toHaveText(thisWeek);
        const moved = (await range.textContent())!;
        await list(page).getByRole('textbox', { name: 'Add a task under Project 1', exact: true }).fill('Half typed');

        await mode(page, 'Tree').click();
        await row(page, 'Project 2').click();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(2)}/descendants/plan$`));
        await expect(list(page).getByText('Step of project 2').first()).toBeVisible();
        await expect(range).toHaveText(moved);
        await expect(list(page).getByRole('textbox', { name: 'Add a task under Project 2', exact: true })).toHaveValue('Half typed');
    });

    // The tree draws what is under a task only while the task is open, so what was added under the
    // task chosen in it is opened where the list shows it.
    test('opens the list in the tree\'s place for what quick add put under the task chosen', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto(`/tasks-next/${uuid(5)}/descendants/status`);
        await mode(page, 'Tree').click();
        await expect(row(page, 'Project 5')).toBeVisible();
        await page.locator('.item-toolbar [aria-haspopup="menu"]').click();
        await page.locator('.v-list-item').filter({ hasText: 'Quick add' }).click();
        const outline = page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
        await outline.locator('.cm-content').click();
        await page.keyboard.type('- Added from the tree');
        await outline.getByRole('button', { name: 'Add 1 task' }).click();
        await page.locator('.v-snackbar').filter({ hasText: 'Added' }).getByRole('button', { name: 'Open' }).click();
        await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid(5)}/descendants/status$`));
        await expect(tree(page)).toBeHidden();
        await expect(list(page).getByText('Added from the tree', { exact: true })).toBeVisible();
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

// A pixel ratio that is not whole leaves the window a fraction of a pixel wide, which Vuetify reads
// rounded and a media query does not: a phone is told by one of them alone, or the tree may be left
// no room at all. Only Firefox takes a ratio from its preferences, at which these viewports come out
// 599.17px and 599.65px wide.
for (const { width, ratio, phone } of [
    { width: 599, ratio: '1.2', phone: true },
    { width: 600, ratio: '0.9', phone: false },
]) {
    test.describe(`at a pixel ratio of ${ratio}`, () => {
        const scaled = test.extend({
            launchOptions: [async ({ launchOptions }, use) => {
                await use({ ...launchOptions, firefoxUserPrefs: { ...launchOptions.firefoxUserPrefs, 'layout.css.devPixelsPerPx': ratio } });
            }, { scope: 'worker' }],
        });
        scaled.use({ viewport: { width, height: HEIGHT } });

        scaled(`draws the tree as ${phone ? 'a phone does' : 'a wider window does'} where the window is ${phone ? 'under' : 'just under'} 600px wide`, async ({ browserName, context, page }) => {
            scaled.skip(browserName !== 'firefox', 'Only Firefox takes a pixel ratio from its preferences.');
            await mockBackend(context, NOTES);
            await page.goto(`/tasks-next/${uuid(1)}/descendants/tree`);
            const shown = await page.evaluate(() => [window.innerWidth, document.documentElement.getBoundingClientRect().width]);
            expect(shown[1], 'the window is a fraction of a pixel under 600px wide').toBeGreaterThan(599);
            expect(shown[1]).toBeLessThan(600);
            expect(shown[0]).toBe(phone ? 599 : 600);
            await expect(row(page, 'Project 1')).toBeVisible();
            const box = (await tree(page).boundingBox())!;
            if (phone) {
                await expect(list(page)).toBeHidden();
                expect(box.y + box.height).toBeGreaterThan(HEIGHT - 10);
                const toolbar = (await page.locator('.item-toolbar').boundingBox())!;
                expect(toolbar.y + toolbar.height).toBeLessThanOrEqual(box.y);
            }
            else {
                // Within the error the fractions of a pixel leave.
                const listBox = (await list(page).boundingBox())!;
                expect(box.x + box.width).toBeLessThanOrEqual(listBox.x + 0.01);
            }
            // And the tasks open as they would on such a window.
            await page.goto('/tasks-next');
            await expect(page).toHaveURL(phone ? /\/tasks-next\/_\/descendants\/tree$/ : /\/tasks-next\/_\/descendants\/plan$/);
        });
    });
}
