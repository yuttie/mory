import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { mockBackend } from './backend';

// What one note leaves behind on a move to another, in the one view that shows them both.
const NOTES = {
    'plan.md': '# Plan\n',
    'other.md': '# Other\n',
};

function editor(page: Page): Locator {
    return page.locator('.cm-content, textarea.simple-editor');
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

async function open(page: Page, name: string): Promise<void> {
    await push(page, `/note/${name.toLowerCase()}.md`);
    await expect(page).toHaveTitle(new RegExp(`^${name} `));
    await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
}

for (const simple of [false, true]) {
    test(`shows a note saved, left and come back to, in the ${simple ? 'simple' : 'rich'} editor`, async ({ context, page }) => {
        await context.addInitScript((value) => localStorage.setItem('use-simple-editor', JSON.stringify(value)), simple);
        const repository = await mockBackend(context, NOTES);
        await page.goto('/note/plan.md');
        await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
        await editor(page).focus();
        await page.keyboard.press('ControlOrMeta+End');
        await page.keyboard.insertText('typed');
        await page.keyboard.press('ControlOrMeta+s');
        await expect.poll(() => repository.writes).toHaveLength(1);
        await expect(page.getByRole('paragraph').filter({ hasText: 'typed' })).toBeVisible();

        await open(page, 'Other');
        await open(page, 'Plan');
        await expect(page.getByRole('paragraph').filter({ hasText: 'typed' })).toBeVisible();
    });
}
