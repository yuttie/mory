import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { mockBackend, uuid } from './backend';

const PROJECT = uuid(1);

const PROJECT_TASK = { [`.tasks/${PROJECT}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Project\n' };

// Opens a new task's editor over the view, and leaves the focus on the page rather than in the
// editor: the parent picker, closed over it, returns the focus to neither.
async function leaveFocusUnderNewTask(page: Page): Promise<Locator> {
    await page.getByRole('listitem').filter({ hasText: /^Add$/ }).first().click();
    await page.locator('.v-menu').getByText('New task', { exact: true }).click();
    const dialog = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    await dialog.getByRole('textbox', { name: 'Title', exact: true }).fill('Write the review');
    const picker = page.getByRole('dialog').filter({ hasText: 'Select a parent for the new task' });
    await dialog.getByRole('button', { name: 'Choose Parent' }).click();
    await picker.getByRole('treeitem', { name: 'Project' }).click();
    await picker.getByRole('button', { name: 'Choose', exact: true }).click();
    await expect(picker).toBeHidden();
    await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);
    return dialog;
}

async function cancel(dialog: Locator) {
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog).toBeHidden();
}

// Typed key by key, as a person types: a shortcut listens for `keydown`, which `fill` never sends.
test('types a slash into the Files search rather than jumping to it', async ({ context, page }) => {
    await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    await page.goto('/files');
    const search = page.getByRole('textbox', { name: 'Search' });
    await search.click();
    await search.pressSequentially('projects/plan');
    await expect(search).toHaveValue('projects/plan');
});

// From the page, and from the note's own editor once it is open.
test('opens, saves and closes a note\'s editor from the keyboard', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    const mode = (name: string) => page.getByRole('button', { name, exact: true });
    await page.keyboard.press('e');
    await expect(page.locator('.cm-content')).toBeFocused();
    await expect(mode('Editor and viewer')).toHaveClass(/v-btn--active/);

    await page.keyboard.type('More text.');
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual(['projects/plan.md']);
    expect(repository.writes[0].content).toContain('More text.');

    await page.keyboard.press('Shift+Enter');
    await expect(mode('Editor')).toHaveClass(/v-btn--active/);
    await page.keyboard.press('Control+Enter');
    await expect(mode('Viewer')).toHaveClass(/v-btn--active/);
});

// The editor is made once its language is loaded, which the note's text does not wait for. Held here
// by the name the dev server gives it: a build names it otherwise, and is held up by nothing.
// Firefox counts the page as loading for as long, so its load cannot be waited for.
async function holdEditor(page: Page): Promise<() => void> {
    const { promise, resolve } = Promise.withResolvers<void>();
    await page.route(/codemirror_lang-markdown/, async (route) => {
        await promise;
        await route.fallback();
    });
    return resolve;
}

test('focuses a note\'s editor opened from the keyboard before it is made', async ({ context, page }) => {
    await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    const release = await holdEditor(page);
    await page.goto('/note/projects/plan.md', { waitUntil: 'commit' });
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await page.keyboard.press('e');
    await expect(page.getByRole('button', { name: 'Editor and viewer', exact: true })).toHaveClass(/v-btn--active/);
    release();
    await expect(page.locator('.cm-content')).toBeFocused();
});

test('leaves the focus where it went while a note\'s editor was being made', async ({ context, page }) => {
    await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    const release = await holdEditor(page);
    await page.goto('/note/projects/plan.md', { waitUntil: 'commit' });
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await page.keyboard.press('e');
    const elsewhere = page.getByRole('button', { name: 'Editor and viewer', exact: true });
    await expect(elsewhere).toHaveClass(/v-btn--active/);
    await elsewhere.focus();
    release();
    await expect(page.locator('.cm-content')).toBeVisible();
    await expect(elsewhere).toBeFocused();
});

// The menu gives the focus back to the item that opened it as it closes, unless the editor has it.
test('focuses the editor of a note begun from a template before it is made', async ({ context, page }) => {
    await mockBackend(context, { 'meeting.template': '# Meeting\n' });
    const release = await holdEditor(page);
    await page.goto('/');
    await page.getByRole('listitem').filter({ hasText: /^Add$/ }).first().click();
    await page.getByRole('listitem').filter({ hasText: 'meeting' }).hover();
    await page.locator('a[href="/create?from=meeting.template"]').filter({ hasText: 'New note' }).click();
    await expect(page.getByRole('heading', { name: 'Meeting' })).toBeVisible();
    await expect(page.locator('.v-menu .v-overlay__content')).toHaveCount(0);
    release();
    await expect(page.locator('.cm-content')).toBeFocused();
});

test('takes no focus under a dialog opened while a note\'s editor was being made', async ({ context, page }) => {
    await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    const release = await holdEditor(page);
    await page.goto('/note/projects/plan.md', { waitUntil: 'commit' });
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await page.keyboard.press('e');
    await expect(page.getByRole('button', { name: 'Editor and viewer', exact: true })).toHaveClass(/v-btn--active/);
    await page.getByRole('button', { name: 'Rename' }).click();
    const name = page.getByRole('textbox', { name: 'New name' });
    await expect(name).toBeFocused();
    // On the page, as a dialog closed over another leaves it.
    await name.blur();
    release();
    await expect(page.locator('.cm-content')).toBeVisible();
    await expect(page.locator('.cm-content')).not.toBeFocused();
    await expect(page.locator('body')).toBeFocused();
});

// A dialog over a note keeps every key from it, wherever the focus is. The parent picker, closed
// over a new task's editor, leaves the focus on the page rather than in the editor beneath it: the
// note took Ctrl+S from there, and saved its own edit along with the task.
test('leaves a note unsaved under a task created with Ctrl+S', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'projects/plan.md': '# Plan\n', ...PROJECT_TASK });
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await page.locator('.cm-content').click();
    await page.keyboard.type('More text.');

    const dialog = await leaveFocusUnderNewTask(page);
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(1);
    // Open still, on the task made.
    await expect(dialog.locator('.editor-title')).toHaveText('Edit task');
    // As long again as the note's save would take, had it started with the task's.
    await page.waitForTimeout(500);
    expect(repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
});

// Ctrl+Enter is the note's too, which shows its editor alone or its viewer: under the dialog it
// stays as it was, and the task is made and the dialog closed.
test('leaves a note as it is under a task created with Ctrl+Enter', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'projects/plan.md': '# Plan\n', ...PROJECT_TASK });
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    const both = page.getByRole('button', { name: 'Editor and viewer', exact: true });
    await both.click();
    await page.locator('.cm-content').click();
    await page.keyboard.type('More text.');

    const dialog = await leaveFocusUnderNewTask(page);
    await page.keyboard.press('Control+Enter');
    await expect(dialog).toBeHidden();
    await page.waitForTimeout(500);
    expect(repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
    await expect(both).toHaveClass(/v-btn--active/);
});

// The note saves with Ctrl+S, and a dialog over it without a Ctrl+S of its own left the key to the
// browser, which offered to save the page. Caps Lock makes the key an `S`.
test('keeps Ctrl+S from the browser under a dialog over a note', async ({ context, page }) => {
    await mockBackend(context, { 'projects/plan.md': '# Plan\n' });
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await expect(page.getByRole('progressbar')).toBeHidden();
    await page.getByRole('button', { name: 'Rename', exact: true }).click();
    await expect(page.getByRole('textbox', { name: 'New name' })).toBeFocused();

    const taken = (key: string) => page.evaluate((key) => {
        const event = new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true });
        document.activeElement!.dispatchEvent(event);
        return event.defaultPrevented;
    }, key);
    expect(await taken('s')).toBe(true);
    expect(await taken('S')).toBe(true);
});

// Each view's own shortcuts wait as the note's do, and work again once the dialog is gone.
for (const address of ['/files', '/search']) {
    test(`leaves the slash on ${address} to a dialog over it`, async ({ context, page }) => {
        await mockBackend(context, PROJECT_TASK);
        await page.goto(address);
        const search = page.getByRole('textbox', { name: 'Search' });
        await expect(search).toBeVisible();
        const dialog = await leaveFocusUnderNewTask(page);
        await page.keyboard.press('/');
        await expect(search).not.toBeFocused();

        await cancel(dialog);
        await page.keyboard.press('/');
        await expect(search).toBeFocused();
    });
}

test('leaves the arrows on the calendar to a dialog over it', async ({ context, page }) => {
    await mockBackend(context, PROJECT_TASK);
    await page.goto('/calendar/month/2026/10/07');
    const dialog = await leaveFocusUnderNewTask(page);
    await page.keyboard.press('ArrowRight');
    // Long enough after the arrow for its move to have ended, had it made one.
    await cancel(dialog);
    await expect(page).toHaveURL(/\/calendar\/month\/2026\/10\/07$/);

    await page.keyboard.press('ArrowRight');
    await expect(page).toHaveURL(/\/calendar\/month\/2026\/11\/07$/);
});
