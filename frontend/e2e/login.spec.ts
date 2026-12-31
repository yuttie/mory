import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';
import { expireSession, logIn } from './session';

const NOTES = {
    'retried.md': '# Retried\n\nLoaded after the login.\n',
    'template.md': '# Template\n\nCopied after the login.\n',
};

// A move within the app, rather than a load of the page.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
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

// Forward to a task's address, once the login is there, opens its editor from the tasks still listed.
test('stays over a dialog that opens after it', async ({ context, page }) => {
    await mockBackend(context, { [`.tasks/${uuid(1)}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Ask\n' });
    await page.goto('/tasks-next/_/descendants/status');
    await page.locator('.status-view .task-list-item').filter({ hasText: 'Ask' }).click();
    const dialog = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    await expect(dialog.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Ask');
    await page.goBack();
    await expect(dialog).toHaveCount(0);
    await comeBackExpired(page);
    await page.goForward();
    await expect(dialog).toBeVisible();
    await logIn(page);
    await expect(dialog.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Ask');
});

test('comes over the question about leaving a note that was open already', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/retried.md');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await page.locator('.cm-content').click();
    await page.keyboard.insertText('typed');
    await push(page, '/note/template.md');
    const question = page.getByRole('dialog').filter({ hasText: 'Leave without saving?' });
    await expect(question).toBeVisible();
    await comeBackExpired(page);
    await logIn(page);
    await question.getByRole('button', { name: 'Stay' }).click();
    await expect(page.locator('.cm-content')).toContainText('typed');
});

// Told as it always was: over the login, as it is gone by the time the reader has logged in.
test('leaves what a view tells of over it', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ status: 500, json: {} }));
    await page.goto('/calendar/month/2026/10/07');
    const told = page.getByText('Could not load imported events');
    await expect(told).toBeVisible();
    await comeBackExpired(page);
    await told.click({ trial: true });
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

test('draws the images of a table that were refused as the session expired', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    await mockBackend(context, {
        'plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'plants.csv': 'name,photo\nfern,fern.png\n',
    });
    let expired = true;
    await context.route(`${API_URL}files/**`, (route) => (expired
        ? route.fulfill({ status: 401 })
        : route.fulfill({ body: '<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"/>', contentType: 'image/svg+xml' })));
    await page.goto('/note/plants.md');
    await expect(page.getByRole('cell', { name: 'fern.png' })).toBeVisible();
    await comeBackExpired(page);
    expired = false;
    await logIn(page);
    await expect(page.getByRole('img', { name: 'fern' })).toHaveJSProperty('naturalWidth', 30);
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

// What was read as the settings opened is what they write a change over, so a save after a read that
// was refused would be refused too, or be told of as over a file that could not be read.
for (const [tab, shown] of [['Task Assessment', 'Say how clear it is.'], ['Calendars', 'Work'], ['AI Actions', 'Shorten']]) {
    test(`asks for a login where the settings opened at ${tab} find the session expired`, async ({ context, page }) => {
        await mockBackend(context, {
            ...NOTES,
            '.mory/task-assessment.md': 'Say how clear it is.\n',
            '.mory/calendars.yaml': 'calendars:\n    - {id: work, name: Work, url: "https://example.com/work.ics", enabled: true}\n',
            '.mory/ai-actions.toml': '[shorten]\nname = "Shorten"\nprompt = "Shorten {{input}}"\n',
        });
        await page.goto('/note/retried.md');
        await expect(page.getByRole('heading', { name: 'Retried' })).toBeVisible();
        await expireSession(page);
        await push(page, '/note/retried.md?config=1');
        const config = page.getByRole('dialog', { name: 'Config' });
        await config.getByRole('tab', { name: tab, exact: true }).click();
        await logIn(page);
        const panel = config.getByRole('tabpanel', { name: tab, exact: true });
        if (tab === 'Task Assessment') {
            await expect(panel.getByRole('textbox', { name: 'Prompt' })).toHaveValue(shown);
        }
        else {
            await expect(panel.getByText(shown, { exact: true })).toBeVisible();
        }
        await expect(page.getByText(/status code 401/)).toHaveCount(0);
    });
}

// Asked for month by month, by nothing that lists the notes again and would find the session expired.
test('draws the imported events of the month gone on to once the reader has logged in', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
        calendars: [{ id: 'work', name: 'Work', error: null }],
        events: [{ calendar: 'work', uid: 'sync@example.com', name: 'Sync', start: '2026-12-16' }],
        series: {},
        truncated: false,
    } }));
    await page.goto('/calendar/month/2026/10/07');
    await expect(page).toHaveTitle(/^Calendar /);
    await expireSession(page);
    await push(page, '/calendar/month/2026/12/07');
    await logIn(page);
    await expect(page.getByText('Sync').first()).toBeVisible();
});

test('opens the task chosen in an expired session once the reader has logged in', async ({ context, page }) => {
    await mockBackend(context, { [`.tasks/${uuid(1)}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Ask\n' });
    await page.goto('/tasks-next/_/descendants/status');
    const listed = page.locator('.status-view .task-list-item').filter({ hasText: 'Ask' });
    await expect(listed).toBeVisible();
    await expireSession(page);
    await listed.click();
    await logIn(page);
    const dialog = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    await expect(dialog.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Ask');
    await expect(page.getByText(/status code 401/)).toHaveCount(0);
});

// Assessed by itself a moment after the last key, so a login it asked for would take the next ones.
test('asks for no login while the title of a task is typed', async ({ context, page }) => {
    await mockBackend(context, { [`.tasks/${uuid(1)}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Ask\n' });
    await page.goto(`/tasks-next/_/descendants/status?task=${uuid(1)}`);
    const dialog = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    const title = dialog.getByRole('textbox', { name: 'Title', exact: true });
    await expect(title).toHaveValue('Ask');
    await expireSession(page);
    const assessed = page.waitForResponse((response) => response.url() === `${API_URL}v2/assess-task`);
    await title.click();
    await title.press('End');
    await page.keyboard.type(' for the');
    expect((await assessed).status()).toBe(401);
    await page.keyboard.type(' figures');
    await expect(title).toHaveValue('Ask for the figures');
    await expect(page.getByRole('heading', { name: 'Login' })).toHaveCount(0);
});

// The assessment reads the prompt itself where the last read of it failed. The settings share that
// read, and are what the reader opened, so they have them log in for it.
test('asks for no login to read the prompt a title typed is assessed by, but for the settings', async ({ context, page }) => {
    await mockBackend(context, {
        [`.tasks/${uuid(1)}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Ask\n',
        '.mory/task-assessment.md': 'Say how clear it is.\n',
    });
    const prompt = `${API_URL}v2/files/.mory/task-assessment.md`;
    await page.route(prompt, (route) => route.abort());
    await page.goto(`/tasks-next/_/descendants/status?task=${uuid(1)}`);
    const title = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') }).getByRole('textbox', { name: 'Title', exact: true });
    await expect(title).toHaveValue('Ask');
    await expireSession(page);
    await page.unroute(prompt);
    const read = page.waitForResponse((response) => response.url() === prompt);
    await title.click();
    await title.press('End');
    await page.keyboard.type(' for the');
    expect((await read).status()).toBe(401);
    await page.keyboard.type(' figures');
    await expect(title).toHaveValue('Ask for the figures');
    await expect(page.getByRole('heading', { name: 'Login' })).toHaveCount(0);
    await push(page, `/tasks-next/_/descendants/status?task=${uuid(1)}&config=1`);
    const config = page.getByRole('dialog', { name: 'Config' });
    await config.getByRole('tab', { name: 'Task Assessment', exact: true }).click();
    await logIn(page);
    await expect(config.getByRole('textbox', { name: 'Prompt' })).toHaveValue('Say how clear it is.');
});
