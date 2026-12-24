import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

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

test('takes a login over a dialog left open', async ({ context, page }) => {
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
    await expect(dialog).toBeVisible();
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
