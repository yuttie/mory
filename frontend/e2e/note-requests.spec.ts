import { expect, test } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

// A path with the characters that end a URL's path early when they are not encoded: a fragment, a
// query and a percent sign.
const ODD_PATH = 'notes/name#draft?100%.md';
const ENCODED_ODD_PATH = 'notes/name%23draft%3F100%25.md';

// A request for the odd path left raw reaches the backend as this one, for the browser drops the
// fragment.
const TRUNCATED_PATH = 'notes/name';

test('reads the note a name with a fragment and a query names', async ({ context, page }) => {
    await mockBackend(context, {
        [ODD_PATH]: '# Odd name\n',
        [TRUNCATED_PATH]: '# Wrong note\n',
    });
    await page.goto(`/note/${ENCODED_ODD_PATH}`);

    await expect(page.getByRole('heading', { name: 'Odd name' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Wrong note' })).toHaveCount(0);
});

test('saves a note to the path its name gives', async ({ context, page }) => {
    const repository = await mockBackend(context, { [ODD_PATH]: '# Odd name\n' });
    await page.goto(`/note/${ENCODED_ODD_PATH}`);
    await expect(page.getByRole('heading', { name: 'Odd name' })).toBeVisible();

    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await page.locator('.cm-content').click();
    await page.keyboard.type('More text.');
    await page.getByTitle('Save').click();

    await expect.poll(() => repository.writes.map((write) => write.path)).toEqual([ODD_PATH]);
});

// The name goes in the body, as it is, rather than in the address.
test('renames a note by the name it is given', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'notes/old.md': '# Old\n' });
    const renames: unknown[] = [];
    page.on('request', (request) => {
        if (request.url() === `${API_URL}v2/renames` && request.postDataJSON().dry_run !== true) {
            renames.push(request.postDataJSON());
        }
    });
    await page.goto('/note/notes/old.md');

    await page.getByRole('button', { name: 'Rename' }).click();
    const field = page.getByLabel('New name');
    await field.fill('name#draft?100%.md');
    await page.getByRole('dialog').getByRole('button', { name: 'Rename' }).click();

    await expect.poll(() => renames).toEqual([{ path: 'notes/old.md', name: 'name#draft?100%.md', dry_run: false }]);
    await expect.poll(() => repository.renames).toEqual([{ from: 'notes/old.md', to: ODD_PATH }]);
});

// moried is asked about each name as it is typed, and says why it would refuse one, as it says why
// a move would be refused: the field shows that, and neither the button nor Enter renames.
test('asks moried about the name typed in the rename dialog', async ({ context, page }) => {
    await mockBackend(context, {
        'notes/old.md': '# Old\n',
        [ODD_PATH]: '# Odd name\n',
    });
    const asked: unknown[] = [];
    page.on('request', (request) => {
        if (request.url() === `${API_URL}v2/renames`) {
            asked.push(request.postDataJSON());
        }
    });
    await page.goto('/note/notes/old.md');

    await page.getByRole('button', { name: 'Rename' }).click();
    const dialog = page.getByRole('dialog');
    const field = page.getByLabel('New name');
    const rename = dialog.getByRole('button', { name: 'Rename' });
    // Opened on its own name, which renames nothing, the name without its extension selected.
    await expect(field).toHaveValue('old.md');
    await expect(field).toBeFocused();
    expect(await field.evaluate((input: HTMLInputElement) => [input.selectionStart, input.selectionEnd])).toEqual([0, 3]);
    await expect(rename).toBeDisabled();

    await field.fill('name#draft?100%.md');
    await expect(dialog.getByText(`${ODD_PATH} already exists`)).toBeVisible();
    await expect(rename).toBeDisabled();
    // Enter waits for the same answer the button does.
    await field.press('Enter');
    await expect(page).toHaveURL(/\/note\/notes\/old\.md$/);

    await field.fill('other/old.md');
    await expect(dialog.getByText('To put it elsewhere, move it.')).toBeVisible();
    await expect(rename).toBeDisabled();

    await field.fill('free.md');
    await expect(dialog.getByText('already exists')).toHaveCount(0);
    await expect(rename).toBeEnabled();
    expect(asked).toContainEqual({ path: 'notes/old.md', name: 'name#draft?100%.md', dry_run: true });
});

test('closes the rename dialog when Enter renames the note', async ({ context, page }) => {
    await mockBackend(context, { 'notes/old.md': '# Old\n' });
    await page.goto('/note/notes/old.md');

    await page.getByRole('button', { name: 'Rename' }).click();
    const dialog = page.getByRole('dialog');
    const field = page.getByLabel('New name');
    await field.fill('new.md');
    // Enter is only taken once the existence check has answered, as the button is only enabled then.
    await expect(dialog.getByRole('button', { name: 'Rename' })).toBeEnabled();
    await field.press('Enter');

    await expect(page).toHaveURL(/\/note\/notes\/new\.md$/);
    await expect(dialog).toBeHidden();
});

// The field keeps the focus while the dialog closes, and the second Enter would ask for the same
// rename again, which moried answers with 404 once the first has renamed the note. The two are
// sent to the field from the page, one task after the other, for the second to come while the
// dialog fades out, as surely as a reader's does in Chromium: Firefox may move the focus first.
test('renames once for Enter pressed twice', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'notes/old.md': '# Old\n' });
    const renamed: unknown[] = [];
    page.on('request', (request) => {
        if (request.url() === `${API_URL}v2/renames` && request.postDataJSON().dry_run !== true) {
            renamed.push(request.postDataJSON());
        }
    });
    await page.goto('/note/notes/old.md');

    await page.getByRole('button', { name: 'Rename' }).click();
    const field = page.getByLabel('New name');
    await field.fill('new.md');
    await expect(page.getByRole('dialog').getByRole('button', { name: 'Rename' })).toBeEnabled();
    await expect(field).toBeFocused();
    const pressedWhileThere = await field.evaluate((input) => new Promise<boolean[]>((resolve) => {
        const press = () => {
            const shown = input.isConnected;
            input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
            return shown;
        };
        const first = press();
        setTimeout(() => resolve([first, press()]), 0);
    }));
    expect(pressedWhileThere).toEqual([true, true]);

    await expect(page).toHaveURL(/\/note\/notes\/new\.md$/);
    await expect.poll(() => repository.renames).toEqual([{ from: 'notes/old.md', to: 'notes/new.md' }]);
    expect(renamed).toHaveLength(1);
    await expect(page.getByText('status code 404')).toHaveCount(0);
});

// A key an input method takes is its own. The Enter that confirms a conversion comes while the
// reading is composed, and moried may have said by then that the reading renames the note; Escape
// gives the reading up, and Vuetify would close the dialog with it.
test('leaves the keys an input method takes to it in the rename field', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Composes through the DevTools protocol, which only Chromium speaks.');
    const repository = await mockBackend(context, { 'notes/old.md': '# Old\n' });
    await page.goto('/note/notes/old.md');
    await page.getByRole('button', { name: 'Rename' }).click();
    const dialog = page.getByRole('dialog');
    const field = page.getByLabel('New name');
    const rename = dialog.getByRole('button', { name: 'Rename' });
    await expect(field).toBeFocused();
    const devtools = await context.newCDPSession(page);

    await devtools.send('Input.imeSetComposition', { text: 'かな', selectionStart: 2, selectionEnd: 2 });
    await expect(field).toHaveValue('かな.md');
    await expect(rename).toBeEnabled();
    const enter = { key: 'Enter', code: 'Enter' };
    await devtools.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...enter, windowsVirtualKeyCode: 229 });
    await devtools.send('Input.insertText', { text: '仮名' });
    await devtools.send('Input.dispatchKeyEvent', { type: 'keyUp', ...enter, windowsVirtualKeyCode: 13 });
    await expect(field).toHaveValue('仮名.md');
    await expect(page.locator('.v-overlay--active[role="dialog"]')).toHaveCount(1);

    await devtools.send('Input.imeSetComposition', { text: 'あ', selectionStart: 1, selectionEnd: 1 });
    await page.keyboard.press('Escape');
    await expect(page.locator('.v-overlay--active[role="dialog"]')).toHaveCount(1);
    expect(repository.renames).toEqual([]);
    await expect(page).toHaveURL(/\/note\/notes\/old\.md$/);
});
