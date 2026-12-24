import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

const NOTES = {
    'retried.md': '# Retried\n\nLoaded after the login.\n',
    'template.md': '# Template\n\nCopied after the login.\n',
};

// As a reader does, by a click in the field: a dialog left open under the login must neither lie over
// it nor take the focus back.
async function logIn(page: Page): Promise<void> {
    const username = page.getByRole('textbox', { name: 'Username' });
    await expect(username).toBeFocused();
    await username.click();
    await page.keyboard.type('test');
    await page.keyboard.press('Tab');
    await page.keyboard.type('password');
    await expect(page.getByLabel('Password')).toHaveValue('password');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeHidden();
}

// What failed for want of a token is retried once the user has logged in again, in the view that
// asked, rather than left for the user to reload.
test('retries a note that failed for want of a token once the user logs in', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    // Registered last, so it answers first: the session expires once, on the note's first request.
    let expired = true;
    await context.route(`${API_URL}v2/files/retried.md`, async (route) => {
        if (expired) {
            expired = false;
            await route.fulfill({ status: 401, json: {} });
            return;
        }
        await route.fallback();
    });

    await page.goto('/note/retried.md');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();

    await page.getByRole('textbox', { name: 'Username' }).fill('test');
    await page.getByLabel('Password').fill('password');
    await page.getByRole('button', { name: 'Login' }).click();

    // The rendered paragraph: the editor, hidden in this mode, holds the same text.
    await expect(page.getByRole('paragraph').filter({ hasText: 'Loaded after the login.' })).toBeVisible();
});

// Retried as a template, not as the note it names: read as a note, it would be taken for one already
// saved, so the new note would be saved without its creation time, and only once edited.
test('retries a template that failed for want of a token once the user logs in', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let expired = true;
    await context.route(`${API_URL}notes/template.md`, async (route) => {
        if (expired) {
            expired = false;
            await route.fulfill({ status: 401, json: {} });
            return;
        }
        await route.fallback();
    });

    await page.goto('/note/new.md?mode=create&template=template.md');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();

    await page.getByRole('textbox', { name: 'Username' }).fill('test');
    await page.getByLabel('Password').fill('password');
    await page.getByRole('button', { name: 'Login' }).click();

    await expect(page.getByRole('paragraph').filter({ hasText: 'Copied after the login.' })).toBeVisible();
    await page.getByTitle('Save').click();
    await expect.poll(() => repository.writes.map((write) => write.path)).toEqual(['new.md']);
    expect(repository.writes[0].content).toMatch(/^---\ncreated_at: /);
});

test('takes a login over a dialog left open, which goes on after it', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    let expired = true;
    await context.route(`${API_URL}v2/note-moves`, async (route) => {
        if (expired) {
            expired = false;
            await route.fulfill({ status: 401, json: {} });
            return;
        }
        await route.fallback();
    });
    await page.goto('/note/retried.md');
    await page.getByRole('button', { name: 'Move' }).click();
    const dialog = page.getByRole('dialog').filter({ hasText: 'Move Note' });
    await dialog.getByText('Template', { exact: true }).click();
    await logIn(page);
    // The place chosen is still there to be asked about, as the notes are still listed.
    await expect(dialog.getByRole('button', { name: 'Move Here' })).toBeEnabled();
});

// Ends the session: moried refuses whatever is asked of it from here on, until the reader logs in.
async function expireSession(page: Page): Promise<void> {
    let expired = true;
    await page.route(`${API_URL}**`, async (route) => {
        if (route.request().url() === `${API_URL}login`) {
            expired = false;
        }
        if (expired) {
            await route.fulfill({ status: 401, body: '' });
            return;
        }
        await route.fallback();
    });
}

// The dialog lists the files as it opens, so the login comes while it is still opening, and it takes
// the focus once it has.
test('keeps the focus in the login from a dialog still opening under it', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/retried.md');
    await expect(page.getByRole('heading', { name: 'Retried' })).toBeVisible();
    await expireSession(page);
    await page.getByRole('button', { name: 'Move' }).click();
    const username = page.getByRole('textbox', { name: 'Username' });
    await expect(username).toBeFocused();
    // Once whatever is being drawn in has been, a progress bar aside, which never ends.
    await page.evaluate(() => Promise.all(document.getAnimations()
        .filter(({ effect, playState }) => playState === 'running' && Number.isFinite(effect?.getComputedTiming().endTime))
        .map((animation) => animation.finished.catch(() => undefined))));
    await expect(username).toBeFocused();
    await logIn(page);
    await expect(page.getByRole('dialog').filter({ hasText: 'Move Note' })).toBeVisible();
});

test('gives the focus back once the reader has logged in', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/retried.md');
    await expect(page.getByRole('heading', { name: 'Retried' })).toBeVisible();
    await page.keyboard.press('e');
    const editor = page.locator('.cm-content');
    await editor.click();
    await page.keyboard.press('Control+End');
    await page.keyboard.type('one');
    await expireSession(page);
    await page.keyboard.press('Control+s');
    await logIn(page);
    await expect(editor).toBeFocused();
    await page.keyboard.type(' two');
    await expect(editor).toContainText('one two');
});

// Comes back to the tab, which asks moried what is new, until that finds the session expired: a
// listing still on its way from before is joined rather than asked for again.
async function comeBackExpired(page: Page): Promise<void> {
    await expireSession(page);
    await expect(async () => {
        await page.evaluate(() => {
            document.dispatchEvent(new Event('visibilitychange'));
            window.dispatchEvent(new FocusEvent('focus'));
        });
        await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible({ timeout: 500 });
    }).toPass();
}

test('leaves a task being edited as it was typed', async ({ context, page }) => {
    const repository = await mockBackend(context, { [`.tasks/${uuid(1)}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Ask\n' });
    await page.goto('/tasks-next/_/descendants/status');
    await page.locator('.status-view .task-list-item').filter({ hasText: 'Ask' }).click();
    const dialog = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    const title = dialog.getByRole('textbox', { name: 'Title', exact: true });
    await title.fill('Ask for the figures');
    await comeBackExpired(page);
    await logIn(page);
    await expect(title).toHaveValue('Ask for the figures');
    await dialog.getByRole('button', { name: 'Save & Close', exact: true }).click();
    await expect.poll(() => repository.taskChanges.map(({ change }) => change)).toEqual([{ title: 'Ask for the figures' }]);
});

test('leaves the settings as they were typed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/retried.md?config=1');
    const config = page.getByRole('dialog', { name: 'Config' });
    await config.getByRole('tab', { name: 'Task Assessment', exact: true }).click();
    const prompt = config.getByRole('textbox', { name: 'Prompt' });
    await prompt.fill('Say how long it takes.');
    await comeBackExpired(page);
    await logIn(page);
    await expect(prompt).toHaveValue('Say how long it takes.');
});

test('leaves a search for a file as it was typed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/retried.md');
    await page.keyboard.press('Control+k');
    const palette = page.getByRole('dialog', { name: 'Search files' });
    const query = palette.getByRole('combobox', { name: 'Search' });
    await query.fill('template');
    await comeBackExpired(page);
    await logIn(page);
    await expect(query).toHaveValue('template');
    await expect(palette.getByRole('option', { name: /Template/ }).first()).toBeVisible();
});

test('shows no settings before the first login', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await context.addInitScript(() => {
        if (sessionStorage.getItem('signed-out') === null) {
            sessionStorage.setItem('signed-out', 'yes');
            localStorage.removeItem('token');
        }
    });
    await page.goto('/note/retried.md?config=1');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
    await expect(page.getByRole('dialog', { name: 'Config' })).toHaveCount(0);
    await logIn(page);
    await expect(page.getByRole('dialog', { name: 'Config' })).toBeVisible();
});
