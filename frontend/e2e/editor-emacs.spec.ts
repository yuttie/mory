import { expect, test } from '@playwright/test';
import type { BrowserContext, Page } from '@playwright/test';
import { mockBackend, uuid } from './backend';

const NOTES = {
    'plan.md': '# Plan\n\nWrite the report\n',
    [`.tasks/${uuid(1)}.md`]: '---\ntask:\n  status:\n    kind: todo\n---\n\n# Report\n\nAsk for figures.\n',
};

async function chooseEmacs(context: BrowserContext): Promise<void> {
    await context.addInitScript(() => {
        localStorage.setItem('editor-keybinding', JSON.stringify('emacs'));
    });
}

// The bindings are loaded once the editor is made, and mark it as they are put in.
async function focusEditor(page: Page, firstLine: string): Promise<void> {
    await expect(page.locator('.cm-emacsMode .cm-line').first()).toHaveText(firstLine);
    await page.locator('.cm-content').focus();
}

async function openPlan(page: Page): Promise<void> {
    await page.goto('/note/plan.md');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await focusEditor(page, '# Plan');
}

// Ctrl+S alone, which searches, then with Ctrl+X before it.
async function expectSearchThenSave(page: Page, saves: () => number): Promise<void> {
    await page.keyboard.type('Now: ');
    await page.keyboard.press('Control+s');
    await expect(page.locator('.cm-search')).toBeVisible();
    // Long enough for a save to have been asked for.
    await page.waitForTimeout(300);
    expect(saves()).toBe(0);

    await page.keyboard.press('Escape');
    await expect(page.locator('.cm-search')).toHaveCount(0);
    await page.keyboard.press('Control+x');
    await page.keyboard.press('Control+s');
    await expect.poll(saves).toBe(1);
    await expect(page.locator('.cm-search')).toHaveCount(0);
}

// Ctrl+K and Ctrl+Y are commands the package defines by name, and the moves are CodeMirror's own:
// the two are registered apart.
test('moves, kills and yanks with the Emacs keys', async ({ context, page }) => {
    await chooseEmacs(context);
    await mockBackend(context, NOTES);
    await openPlan(page);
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

// Playwright's keyboard is a US one, so the keys are sent as a browser tells of them on Dvorak: by
// what they type, and by where they are.
test('goes by the letters typed on Dvorak, not by those engraved', async ({ context, page }) => {
    await chooseEmacs(context);
    const repository = await mockBackend(context, NOTES);
    await openPlan(page);
    const lines = page.locator('.cm-line');
    const press = (key: string, code: string, held: 'ctrlKey' | 'altKey' = 'ctrlKey') => page.locator('.cm-content').evaluate((content, init) => {
        content.dispatchEvent(new KeyboardEvent('keydown', { ...init, bubbles: true, cancelable: true }));
    }, { key, code, keyCode: key.toUpperCase().charCodeAt(0), [held]: true });

    await press('n', 'KeyL');
    await press('n', 'KeyL');
    await press('f', 'KeyY', 'altKey');
    // The key engraved N.
    await press('b', 'KeyN');
    await press('k', 'KeyV');
    await expect(lines).toHaveText(['# Plan', '', 'Writ', '']);

    await press('s', 'Semicolon');
    await expect(page.locator('.cm-search')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.cm-search')).toHaveCount(0);
    expect(repository.writes).toEqual([]);
    await press('x', 'KeyB');
    await press('s', 'Semicolon');
    await expect.poll(() => repository.writes.map(({ content }) => content)).toEqual(['# Plan\n\nWrit\n']);
});

test('searches a note with Ctrl+S, and saves it with Ctrl+X Ctrl+S', async ({ context, page }) => {
    await chooseEmacs(context);
    const repository = await mockBackend(context, NOTES);
    await openPlan(page);
    await expectSearchThenSave(page, () => repository.writes.length);
});

test('searches a task with Ctrl+S, and saves it with Ctrl+X Ctrl+S', async ({ context, page }) => {
    await chooseEmacs(context);
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${uuid(1)}`);
    await focusEditor(page, 'Ask for figures.');
    await expectSearchThenSave(page, () => repository.taskChanges.length);
});

// The panel the search is typed in has keys of its own, and leaves the others to the view.
test('goes on with a search with Ctrl+S, and saves from it with Ctrl+X Ctrl+S', async ({ context, page }) => {
    await chooseEmacs(context);
    const repository = await mockBackend(context, { 'plan.md': '# Plan\n\nThe report\nA report\nNo report\n' });
    await openPlan(page);
    const found = page.locator('.cm-searchMatch-selected');
    const line = page.locator('.cm-line').filter({ has: found });
    await page.keyboard.type('Now: ');
    await page.keyboard.press('Control+s');
    await expect(page.locator('.cm-search [name=search]')).toBeFocused();
    await page.keyboard.type('report');

    await page.keyboard.press('Control+s');
    await expect(line).toHaveText('The report');
    await page.keyboard.press('Control+s');
    await expect(line).toHaveText('A report');
    await page.keyboard.press('Control+r');
    await expect(line).toHaveText('The report');
    await page.keyboard.type('nowhere');
    await page.keyboard.press('Control+s');
    // Long enough for a save to have been asked for.
    await page.waitForTimeout(300);
    expect(repository.writes).toEqual([]);

    await page.keyboard.press('Control+x');
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(1);
    await page.keyboard.press('Control+a');
    await page.keyboard.type('report');
    await page.keyboard.press('Control+s');
    await expect(found).toHaveCount(1);
    expect(repository.writes).toHaveLength(1);
});
