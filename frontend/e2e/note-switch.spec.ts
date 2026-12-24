import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

// What one note leaves behind on a move to another, in the one view that shows them both.
const NOTES = {
    'plan.md': '# Plan\n',
    'other.md': '# Other\n',
    'week.template': '# Week\n',
};

function editor(page: Page): Locator {
    return page.locator('.cm-content, textarea.simple-editor');
}

// A move within the app, as a link in the note would make, rather than a load of the page.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
}

// Holds back what is asked of `path` until told to let it through.
async function hold(page: Page, path: string): Promise<() => void> {
    let release = (): void => {};
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}${path}`, async (route) => {
        await released;
        await route.fallback();
    });
    return release;
}

// What was asked to be saved, whether the mock backend would take it or not.
function savesAsked(page: Page): string[] {
    const saves: string[] = [];
    page.on('request', (request) => {
        if (request.method() === 'PUT') {
            saves.push(decodeURIComponent(new URL(request.url()).pathname));
        }
    });
    return saves;
}

async function type(page: Page, text: string): Promise<void> {
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await editor(page).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.insertText(text);
}

// Refuses what is first asked of `path`, as moried does once the session has expired.
async function expireSession(page: Page, path: string): Promise<void> {
    let expired = false;
    await page.route(`${API_URL}${path}`, async (route) => {
        if (expired) {
            await route.fallback();
            return;
        }
        expired = true;
        await route.fulfill({ status: 401, json: {} });
    });
}

async function logIn(page: Page): Promise<void> {
    await page.getByRole('textbox', { name: 'Username' }).fill('test');
    await page.getByLabel('Password').fill('password');
    await page.getByRole('button', { name: 'Login' }).click();
    await expect(page.getByRole('heading', { name: 'Login' })).toBeHidden();
}

function leaveQuestion(page: Page): Locator {
    return page.getByRole('dialog').filter({ hasText: 'Leave without saving?' });
}

async function open(page: Page, name: string): Promise<void> {
    await push(page, `/note/${name.toLowerCase()}.md`);
    await expect(page).toHaveTitle(new RegExp(`^${name} `));
    await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
}

for (const simple of [false, true]) {
    test(`shows a note saved, left and come back to, in the ${simple ? 'simple' : 'rich'} editor`, async ({ context, page }) => {
        await context.addInitScript((value) => localStorage.setItem('use-simple-editor', JSON.stringify(value)), simple);
        const repository = await mockBackend(context, NOTES);
        await page.goto('/note/plan.md');
        await type(page, 'typed');
        await page.keyboard.press('ControlOrMeta+s');
        await expect.poll(() => repository.writes).toHaveLength(1);
        await expect(page.getByRole('paragraph').filter({ hasText: 'typed' })).toBeVisible();

        await open(page, 'Other');
        await open(page, 'Plan');
        await expect(page.getByRole('paragraph').filter({ hasText: 'typed' })).toBeVisible();
    });
}

// Both the note left with an edit and one never saved, which is always there to save.
for (const from of ['/note/plan.md', '/note/new.md?mode=create']) {
    for (const [to, read] of [
        ['/note/other.md', 'v2/files/other.md'],
        ['/note/none.md', 'v2/files/none.md'],
        ['/note/another.md?mode=create&template=week.template', 'notes/week.template'],
    ]) {
        test(`saves nothing of ${from} while ${to} is read`, async ({ context, page }) => {
            await mockBackend(context, NOTES);
            const saves = savesAsked(page);
            const release = await hold(page, read);
            await page.goto(from);
            await expect(page).toHaveTitle(/^(Plan|new\.md) /);
            await type(page, 'typed');
            await push(page, to);
            await leaveQuestion(page).getByRole('button', { name: 'Leave' }).click();
            await expect(page).toHaveURL(new RegExp(`${to.replaceAll('?', '\\?')}$`));
            await expect(page.getByTitle('Save')).toHaveClass(/v-icon-btn--disabled/);
            await page.keyboard.press('ControlOrMeta+s');
            await page.waitForTimeout(300);
            release();
            await expect(page).toHaveTitle(/^(Other|none\.md|Week) /);
            await page.waitForTimeout(300);
            expect(saves).toEqual([]);
        });
    }
}

test('saves nothing at an address opened, while the note there is read', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const saves = savesAsked(page);
    const release = await hold(page, 'v2/files/none.md');
    await page.goto('/note/none.md');
    await expect(page.getByTitle('Save')).toHaveClass(/v-icon-btn--disabled/);
    await page.keyboard.press('ControlOrMeta+s');
    await page.waitForTimeout(300);
    release();
    await expect(page.getByRole('heading', { name: 'Not Found' })).toBeVisible();
    expect(saves).toEqual([]);
});

test('asks once about an edit left, not again while the next note is read', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'third.md': '# Third\n' });
    const release = await hold(page, 'v2/files/other.md');
    let asked = 0;
    page.on('dialog', (dialog) => {
        asked += 1;
        void dialog.accept();
    });
    await page.goto('/note/plan.md');
    await type(page, 'typed');
    await push(page, '/note/other.md');
    await leaveQuestion(page).getByRole('button', { name: 'Leave' }).click();
    await expect(page).toHaveURL(/other\.md$/);
    await open(page, 'Third');
    await expect(leaveQuestion(page)).toBeHidden();
    release();
    await push(page, '/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    expect(asked).toBe(0);
});

for (const [to, path] of [
    ['/note/plan.md', 'v2/files/plan.md'],
    ['/note/another.md?mode=create&template=week.template', 'notes/week.template'],
]) {
    test(`reads nothing into the note gone back to from a login ${to} asked for`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await expireSession(page, path);
        await page.goto('/note/new.md?mode=create');
        await expect(page).toHaveTitle(/^new\.md /);
        await push(page, to);
        await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
        await page.goBack();
        await expect(page).toHaveURL(/new\.md\?mode=create$/);
        await logIn(page);
        await page.waitForTimeout(300);
        await expect(page).toHaveTitle(/^new\.md /);
        await expect(editor(page)).toContainText('# new.md');
    });
}

test('saves a note at its own address where its reader goes back from the login the save asked for', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await expireSession(page, 'notes/new.md');
    await page.goto('/note/none.md');
    await expect(page.getByRole('heading', { name: 'Not Found' })).toBeVisible();
    await push(page, '/note/new.md?mode=create');
    await expect(page).toHaveTitle(/^new\.md /);
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
    await page.goBack();
    await expect(page).toHaveURL(/none\.md$/);
    await logIn(page);
    await expect(page.getByRole('heading', { name: 'Not Found' })).toBeVisible();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual(['new.md']);
    await expect(page).toHaveURL(/none\.md$/);
});

// Asked over the login, which the browser's Back is not kept from, and answered with the keyboard.
test('asks about leaving over the login a save asked for', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/other.md');
    await expect(page).toHaveTitle(/^Other /);
    await push(page, '/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    await type(page, 'typed');
    await expireSession(page, 'notes/plan.md');
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
    await page.goBack();
    const leaveIt = leaveQuestion(page).getByRole('button', { name: 'Leave' });
    // Once the question has opened: until Vuetify counts it as the topmost dialog, a moment after it
    // is drawn, the login takes back a focus that moves.
    await leaveIt.click({ trial: true });
    await leaveIt.focus();
    await expect(leaveIt).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/other\.md$/);
    await logIn(page);
    await expect.poll(() => repository.writes.map(({ path, content }) => [path, content.includes('typed')])).toEqual([['plan.md', true]]);
    await expect(page).toHaveTitle(/^Other /);
});

// The save left waiting for the login is made after it, and the note is read again for its reader: read
// first, it would be shown without what was typed, and as saved.
test('shows what a save wrote to a reader who left the note under the login and came back', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/files/notes');
    await expect(page.locator('.file-table')).toContainText('Plan');
    await push(page, '/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    await type(page, 'typed');
    // Slow enough for a read asked beside it to be answered first.
    await page.route(`${API_URL}notes/plan.md`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    await expireSession(page, 'notes/plan.md');
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeVisible();
    await page.goBack();
    await leaveQuestion(page).getByRole('button', { name: 'Leave' }).click();
    await expect(editor(page)).toHaveCount(0);
    await page.goForward();
    await expect(page).toHaveURL(/plan\.md$/);
    await logIn(page);
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(editor(page)).toContainText('typed');
    expect(repository.writes.map(({ path }) => path)).toEqual(['plan.md']);
});

// Coming back to the window compares the note shown with what is upstream, and a click on an event
// alarm does both at once: it brings the window up and moves to the alarm's note.
async function comeBack(page: Page): Promise<void> {
    await page.evaluate(() => window.dispatchEvent(new FocusEvent('focus')));
}

// As it stands, since what is said of a comparison goes away by itself in a second.
async function comparisonsTold(page: Page): Promise<string[]> {
    await page.waitForTimeout(300);
    return page.locator('.v-snackbar').allInnerTexts();
}

test('says nothing of the note moved to from a comparison of the one before', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    // Changed elsewhere since.
    await page.route(`${API_URL}v2/files/plan.md`, (route) => route.fulfill({ body: '# Plan B\n', contentType: 'text/plain' }));
    const release = await hold(page, 'v2/files/plan.md');
    await comeBack(page);
    await open(page, 'Other');
    const compared = page.waitForResponse(/v2\/files\/plan\.md$/);
    release();
    await compared;
    expect(await comparisonsTold(page)).toEqual([]);

    // One of the note moved to is still told.
    await comeBack(page);
    expect(await comparisonsTold(page)).toEqual(['This is the latest version.']);
});

test('compares a note being read with nothing of the one before', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    // The read that shows the note, let through only after any made to compare it.
    let asked = 0;
    let release = (): void => {};
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/files/other.md`, async (route) => {
        asked += 1;
        if (asked === 1) {
            await released;
        }
        await route.fallback();
    });
    await push(page, '/note/other.md');
    await expect.poll(() => asked).toBe(1);
    await comeBack(page);
    expect(await comparisonsTold(page)).toEqual([]);
    release();
    await expect(page).toHaveTitle(/^Other /);
});

// Each is opened of one note, and asks nothing more once another is shown under it, as a click on an
// event alarm does: the answer would be made of the note moved to.
test('closes the Rename and Move dialogs with the note they were opened for', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    const dialog = page.getByRole('dialog');
    await page.getByRole('button', { name: 'Rename' }).click();
    await dialog.getByRole('textbox', { name: 'New name' }).fill('project.md');
    await expect(dialog.getByRole('button', { name: 'Rename', exact: true })).toBeEnabled();
    await open(page, 'Other');
    await expect(dialog).toHaveCount(0);

    await page.getByRole('button', { name: 'Move' }).click();
    await expect(dialog).toContainText('Other');
    await open(page, 'Plan');
    await expect(dialog).toHaveCount(0);
    expect(repository.renames).toEqual([]);
});

test('asks no more about writing over a note left', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const saves = savesAsked(page);
    await page.goto('/note/plan.md');
    await type(page, 'typed');
    // Changed elsewhere since.
    await page.route(`${API_URL}notes/plan.md`, (route) => route.fulfill({ status: 412, json: {} }));
    await page.route(`${API_URL}v2/files/plan.md`, (route) => route.fulfill({
        body: '# Plan B\n',
        headers: { etag: '"b"', 'access-control-expose-headers': 'ETag' },
        contentType: 'text/plain',
    }));
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.getByRole('dialog')).toContainText('Really overwrite note?');
    await push(page, '/note/other.md');
    await leaveQuestion(page).getByRole('button', { name: 'Leave' }).click();
    await expect(page).toHaveTitle(/^Other /);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(saves).toEqual(['/api/notes/plan.md']);
});

// Renamed by moried while the answer is on its way, the note is not found at its old path by a
// reader who left it and came back meanwhile.
for (const back of ['found gone', 'being read']) {
    test(`reads a note renamed, left and come back to where it now is, ${back}`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/note/plan.md');
        await expect(page).toHaveTitle(/^Plan /);
        const answer = await hold(page, 'v2/renames');
        await page.route(`${API_URL}v2/renames`, async (route) => {
            // Only the rename itself is held, not the questions about the name typed.
            await (route.request().postDataJSON().dry_run ? route.fulfill({ json: { renames: [{ from: 'plan.md', to: 'project.md' }], commit: null } }) : route.fallback());
        });
        await page.getByRole('button', { name: 'Rename' }).click();
        const dialog = page.getByRole('dialog');
        await dialog.getByRole('textbox', { name: 'New name' }).fill('project.md');
        await dialog.getByRole('button', { name: 'Rename', exact: true }).click();
        await open(page, 'Other');

        await page.route(`${API_URL}v2/files/plan.md`, (route) => route.fulfill({ status: 404, json: {} }));
        const read = back === 'being read' ? await hold(page, 'v2/files/plan.md') : undefined;
        await push(page, '/note/plan.md');
        await expect(page).toHaveURL(/plan\.md$/);
        if (read === undefined) {
            await expect(page.getByRole('heading', { name: 'Not Found' })).toBeVisible();
        }
        answer();
        await expect(page).toHaveURL(/project\.md$/);
        read?.();
        await expect(page).toHaveTitle(/^Plan /);
        await expect(page.getByRole('heading', { name: 'Plan', exact: true })).toBeVisible();
        await expect(page.getByRole('heading', { name: 'Not Found' })).toHaveCount(0);
    });
}

// What was asked of a note and failed is told, wherever its reader is by then: a new note nothing was
// typed in is left without a question.
for (const [to, shown] of [['/note/other.md', /^Other /], ['/files', /^Files /]] as const) {
    test(`says of a note left for ${to} that it was not saved`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.route(`${API_URL}notes/new.md`, (route) => route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' }));
        const answer = await hold(page, 'notes/new.md');
        await page.goto('/note/new.md?mode=create');
        await expect(page).toHaveTitle(/^new\.md /);
        const asked = page.waitForRequest((request) => request.method() === 'PUT');
        await page.keyboard.press('ControlOrMeta+s');
        await asked;
        await push(page, to);
        await expect(page).toHaveTitle(shown);
        answer();
        const notice = page.locator('.v-snackbar').filter({ hasText: '"new.md", left meanwhile, was not saved: No room for it.' });
        await expect(notice).toBeVisible();
        await expect(notice.getByRole('button', { name: 'Copy' })).toBeVisible();
    });

    test(`says of a note left for ${to} that it was not renamed`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/note/plan.md');
        await expect(page).toHaveTitle(/^Plan /);
        await page.getByRole('button', { name: 'Rename' }).click();
        const dialog = page.getByRole('dialog');
        await dialog.getByRole('textbox', { name: 'New name' }).fill('project.md');
        await expect(dialog.getByRole('button', { name: 'Rename', exact: true })).toBeEnabled();
        await page.route(`${API_URL}v2/renames`, (route) => route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' }));
        const answer = await hold(page, 'v2/renames');
        await dialog.getByRole('button', { name: 'Rename', exact: true }).click();
        await push(page, to);
        await expect(page).toHaveTitle(shown);
        answer();
        await expect(page.getByText('"plan.md", left meanwhile, was not renamed: No room for it.')).toBeVisible();
    });
}

// Back on the note by way of another view, its reader has a view of it that was not asked for the rename.
test('says of a note left for the files and come back to that it was not renamed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    await page.getByRole('button', { name: 'Rename' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'New name' }).fill('project.md');
    await expect(dialog.getByRole('button', { name: 'Rename', exact: true })).toBeEnabled();
    await page.route(`${API_URL}v2/renames`, (route) => route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' }));
    const answer = await hold(page, 'v2/renames');
    await dialog.getByRole('button', { name: 'Rename', exact: true }).click();
    await push(page, '/files');
    await expect(page).toHaveTitle(/^Files /);
    await push(page, '/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    answer();
    await expect(page.getByText('"plan.md", left meanwhile, was not renamed: No room for it.')).toBeVisible();
});

// Its text has fewer characters in the editor, where a line ends with one, than moried sent.
test('opens a note whose lines end with CRLF where the cursor was further down in the one left', async ({ context, page }) => {
    await mockBackend(context, { 'plan.md': `# Plan\n\n${'Buy bread. '.repeat(10)}\n`, 'sheet.md': '# Sheet\r\n\r\nOne.\r\n' });
    await page.goto('/note/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await type(page, 'And tea.');
    await page.getByTitle('Save').click();
    await expect(page.getByTitle('Save')).toHaveClass(/v-icon-btn--disabled/);
    await push(page, '/note/sheet.md');
    await expect(page.getByRole('heading', { name: 'Sheet' })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(page.locator('.cm-line')).toHaveText(['# Sheet', '', 'One.', '']);
    await expect(page.getByRole('progressbar')).toHaveCount(0);
});
