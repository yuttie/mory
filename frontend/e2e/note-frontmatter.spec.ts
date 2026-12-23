import { expect, test, type Page } from '@playwright/test';
import { mockBackend } from './backend';

const CALENDARS = `categories:
  meeting:
    name: "[MTG] {{name}}"
  holiday:
    color: green
`;

const NOTE = `---
tags: [work]
events:
  Weekly:
    start: 2026-12-23 10:00:00+09:00
    categori: meeting
    category: metting
---

# Weekly
`;

async function openEditor(page: Page, path: string): Promise<void> {
    await page.goto(`/note/${path}`);
    await expect(page.getByRole('progressbar')).toBeHidden();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await expect(page.locator('.cm-content')).toBeVisible();
}

test('marks a mistake in the frontmatter where it is, and says it beside the note', async ({ context, page }) => {
    await mockBackend(context, { 'weekly.md': NOTE, '.mory/calendars.yaml': CALENDARS }, { zone: 'Asia/Tokyo' });
    await openEditor(page, 'weekly.md');

    await expect(page.locator('.cm-lintRange-warning')).toHaveText('categori');
    await expect(page.locator('.cm-lintRange-error')).toHaveText('metting');
    await expect(page.locator('.cm-lineNumbers .cm-line-with-warning')).toHaveText('6');
    await expect(page.locator('.cm-lineNumbers .cm-line-with-error')).toHaveText('7');
    await page.locator('.cm-lintRange-error').hover();
    await expect(page.locator('.cm-tooltip-lint')).toHaveText('Invalid category "metting" of "Weekly". Did you mean meeting?');

    await page.getByRole('button', { name: 'Show metadata and contents' }).click();
    await page.getByRole('button', { name: 'Metadata', exact: true }).click();
    await expect(page.locator('.problems li')).toHaveText([
        'Line 6: categori is no key mory reads here. Did you mean category?',
        'Line 7: Invalid category "metting" of "Weekly". Did you mean meeting?',
    ]);

    // Mended, both are gone.
    await page.locator('.cm-lintRange-error').dblclick();
    await page.keyboard.type('meeting');
    await page.locator('.cm-lintRange-warning').dblclick();
    await page.keyboard.type('note');
    await expect(page.locator('.cm-lintRange')).toHaveCount(0);
    await expect(page.locator('.cm-line-with-error, .cm-line-with-warning')).toHaveCount(0);
    await expect(page.locator('.problems')).toHaveCount(0);
});

test('marks nothing in a file that is no note', async ({ context, page }) => {
    await mockBackend(context, { 'settings.yaml': '---\ntag: a\nevents: 5\n---\n' });
    await page.goto('/note/settings.yaml');
    await expect(page.locator('.cm-content')).toContainText('events: 5');
    // Longer than the editor waits before it checks.
    await page.waitForTimeout(1000);
    await expect(page.locator('.cm-lintRange')).toHaveCount(0);
});
