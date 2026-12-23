import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { mockBackend } from './backend';

const NOTES = {
    'plan.md': '---\ntags: [work]\n---\n# Plan\n\n## Steps\n\nText.\n',
    'dates.md': '---\ntags: [dates]\n---\n',
    'empty.md': '',
};

// What the note view says of the note besides the text itself.
async function expectNothingOfThePlan(page: Page): Promise<void> {
    await expect(page).not.toHaveTitle(/Plan/);
    await expect(page.getByRole('banner')).not.toContainText('Plan');
    const contents = page.locator('.toc');
    await expect(contents).toContainText('Table of Contents');
    await expect(contents).not.toContainText('Steps');
}

async function openPlan(page: Page): Promise<void> {
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/Plan/);
    await page.getByRole('button', { name: 'Show metadata and contents' }).click();
    await expect(page.locator('.toc')).toContainText('Steps');
}

test('says of a note with no text under its frontmatter what is its own', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openPlan(page);
    await page.getByRole('button', { name: /^Metadata/ }).click();
    const metadata = page.locator('.metadata-content');
    await expect(metadata).toContainText('work');

    await page.locator('a[href="/note/dates.md"]').click();
    await expect(metadata).toContainText('dates');
    await expect(metadata).not.toContainText('work');
    await expectNothingOfThePlan(page);
});

test('says nothing of the note before in an empty one', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openPlan(page);
    await page.locator('a[href="/note/empty.md"]').click();
    await expect(page).toHaveURL(/empty/);
    await expectNothingOfThePlan(page);
    await expect(page.locator('.metadata-content')).toHaveCount(0);
});

test('says nothing more of a text once all of it is deleted', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openPlan(page);
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await page.locator('.cm-content').click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await expectNothingOfThePlan(page);
});
