import { expect, test } from '@playwright/test';
import type { BrowserContext, Page } from '@playwright/test';
import { mockBackend } from './backend';

const NOTES = {
    'plan.md': '# Plan\n\nWrite the report\n',
};

// The bindings are loaded once the editor is made, and mark it as they are put in.
async function openPlan(context: BrowserContext, page: Page): Promise<void> {
    await context.addInitScript(() => {
        localStorage.setItem('editor-keybinding', JSON.stringify('emacs'));
    });
    await page.goto('/note/plan.md');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-emacsMode .cm-line').first()).toHaveText('# Plan');
    await page.locator('.cm-content').focus();
}

// Ctrl+K and Ctrl+Y are commands the package defines by name, and the moves are CodeMirror's own:
// the two are registered apart.
test('moves, kills and yanks with the Emacs keys', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openPlan(context, page);
    const lines = page.locator('.cm-line');

    await page.keyboard.press('Control+n');
    await page.keyboard.press('Control+n');
    await page.keyboard.press('Alt+f');
    await page.keyboard.press('Control+k');
    await expect(lines).toHaveText(['# Plan', '', 'Write', '']);

    await page.keyboard.press('Control+a');
    await page.keyboard.press('Control+y');
    await expect(lines).toHaveText(['# Plan', '', ' the reportWrite', '']);
});
