import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { mockBackend } from './backend';

const FILES = {
    'plan.md': '# Plan\n\n[Style](/.mory/custom.css)\n',
    '.mory/custom.css': 'a {\n\n}\n',
};

function offers(page: Page): Locator {
    return page.locator('.cm-tooltip-autocomplete li');
}

// Types the start of a property on the second line, which is blank in either file.
async function typeProperty(page: Page): Promise<void> {
    await page.locator('.cm-line').nth(1).click();
    await page.keyboard.type('col');
    await expect(page.locator('.cm-line').nth(1)).toHaveText('col');
}

// The note view stays from one file to the next, whatever each is written in.
test('completes a style sheet opened after a note', async ({ context, page }) => {
    await mockBackend(context, FILES);
    await page.goto('/note/plan.md');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-content')).toContainText('# Plan');
    await page.getByRole('link', { name: 'Style' }).click();
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-line').first()).toHaveText('a {');
    await typeProperty(page);
    await expect(offers(page).first()).toHaveText('color');
});

test('offers no style in a note opened after a style sheet', async ({ context, page }) => {
    await mockBackend(context, FILES);
    await page.goto('/note/.mory/custom.css');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-line').first()).toHaveText('a {');
    await page.locator('a[href="/note/plan.md"]').click();
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-line').first()).toHaveText('# Plan');
    await typeProperty(page);
    // As long as the list takes to come up, and more.
    await page.waitForTimeout(300);
    await expect(offers(page)).toHaveCount(0);
});
