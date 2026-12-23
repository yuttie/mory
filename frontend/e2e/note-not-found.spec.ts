import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

const NOTES = {
    'plan.md': '# Plan\n',
    'other.md': '# Other\n',
    'broken.template': '# Broken\n',
};

function editor(page: Page): Locator {
    return page.locator('.cm-content');
}

// A move within the app, as a link in the note would make, rather than a load of the page.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
}

// Every save asked for, whether the mock backend would take it or not.
function countSaves(page: Page): () => number {
    let saves = 0;
    page.on('request', (request) => {
        if (request.method() === 'PUT') {
            saves += 1;
        }
    });
    return () => saves;
}

async function expectNotFound(page: Page, title: RegExp): Promise<void> {
    await expect(page.getByRole('heading', { name: 'Not Found' })).toBeVisible();
    await expect(page).toHaveTitle(title);
}

// Long enough for a save to have been asked for.
async function pressSave(page: Page): Promise<void> {
    await page.keyboard.press('ControlOrMeta+s');
    await page.waitForTimeout(300);
}

async function openPlan(page: Page): Promise<void> {
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan/);
}

test('says of a path with no note nothing of the note before', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const saves = countSaves(page);
    await openPlan(page);
    await push(page, '/note/none.md');
    await expectNotFound(page, /^none\.md/);

    // Coming back to the window compares the note shown with what is upstream.
    const compared = page.waitForResponse(/v2\/files\/none\.md/);
    await page.evaluate(() => window.dispatchEvent(new FocusEvent('focus')));
    await compared;
    await page.waitForTimeout(300);
    await expect(page.getByText('Upstream has been deleted.')).toHaveCount(0);

    await pressSave(page);
    expect(saves()).toBe(0);
});

test('drops the edits left behind on the way to a path with no note', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const saves = countSaves(page);
    let asked = 0;
    page.on('dialog', (dialog) => {
        asked += 1;
        void dialog.accept();
    });
    await openPlan(page);
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await editor(page).click();
    await page.keyboard.type('Unsaved.');
    await push(page, '/note/none.md');
    await page.getByRole('dialog').getByRole('button', { name: 'Leave' }).click();
    await expectNotFound(page, /^none\.md/);

    await pressSave(page);
    expect(saves()).toBe(0);
    await page.reload();
    await expectNotFound(page, /^none\.md/);
    expect(asked).toBe(0);
});

test('makes no note of a new one left for a path with no note', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/new.md?mode=create');
    await expect(editor(page)).toContainText('# new.md');
    await push(page, '/note/none.md');
    await expectNotFound(page, /^none\.md/);
    await pressSave(page);
    expect(repository.writes).toEqual([]);
});

test('makes no note at a path opened with none there', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/none.md');
    await expectNotFound(page, /^none\.md/);
    await pressSave(page);
    expect(repository.writes).toEqual([]);
});

test('makes no note of the one before where a template is missing', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openPlan(page);
    await push(page, '/note/new.md?mode=create&template=missing.template');
    await expectNotFound(page, /^new\.md/);
    await pressSave(page);
    expect(repository.writes).toEqual([]);
});

test('begins a new note empty where its template cannot be read', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}notes/broken.template`, (route) => route.fulfill({ status: 500 }));
    await openPlan(page);
    await push(page, '/note/new.md?mode=create&template=broken.template');
    await expect(page.getByText('status code 500')).toBeVisible();
    await expect(page).toHaveTitle(/^new\.md/);
    await expect(editor(page)).toHaveText('');
});

test('opens and saves the next note after a path with none', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openPlan(page);
    await push(page, '/note/none.md');
    await expectNotFound(page, /^none\.md/);
    await push(page, '/note/other.md');
    await expect(page).toHaveTitle(/^Other/);
    await page.getByRole('button', { name: 'Editor', exact: true }).click();
    await editor(page).click();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type('More.');
    await page.keyboard.press('ControlOrMeta+s');
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual(['other.md']);
});
