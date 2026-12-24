import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

// What a view or a dialog was asked for, refused once its reader has gone from it. They would take it
// for done, with what shows its errors gone.
const TASK = uuid(1);
const NOTES = {
    'ideas.md': '# Ideas\n',
    [`.tasks/${TASK}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Write the report\n\nAsk for the figures.\n',
    '.mory/plans/2026-09.yaml': `2026-09-30:\n    - task: ${TASK}\n`,
};

// A move within the app, as a click on an event alarm makes whatever is open.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
}

// Has `method` of `path` refused, once told to answer.
async function refuse(page: Page, method: string, path: string): Promise<{ asked: Promise<unknown>; answer: () => void }> {
    let answer = (): void => {};
    const answered = new Promise<void>((resolve) => {
        answer = resolve;
    });
    await page.route(`${API_URL}${path}`, async (route) => {
        if (route.request().method() !== method) {
            await route.fallback();
            return;
        }
        await answered;
        await route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' });
    });
    const asked = page.waitForRequest((request) => request.method() === method && request.url() === `${API_URL}${path}`);
    return { asked, answer };
}

function notice(page: Page, text: string): Locator {
    return page.locator('.v-snackbar').filter({ hasText: text });
}

function editor(page: Page): Locator {
    return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
}

async function leave(page: Page): Promise<void> {
    await push(page, '/note/ideas.md');
    await expect(page).toHaveTitle(/^Ideas /);
}

// The clipboard is not every browser's to read, nor a test's to ask for.
async function keepCopied(page: Page): Promise<void> {
    await page.addInitScript(() => {
        Object.defineProperty(navigator, 'clipboard', {
            value: {
                writeText: async (text: string) => {
                    document.body.dataset.copied = text;
                },
            },
        });
    });
}

// What a notice tells stays until its reader has taken what it holds.
async function expectToCopy(page: Page, told: Locator, text: string): Promise<void> {
    await expect(told).toBeVisible();
    await told.getByRole('button', { name: 'Copy' }).click();
    await expect(told).toBeHidden();
    await expect(page.locator('body')).toHaveAttribute('data-copied', text);
}

// The editor closed while its save runs holds nothing by the time the save is refused, whether its
// view was left as well or not. What it held is given whole, its fields as well as its text.
for (const left of [true, false]) {
    test(`gives what the task editor held where a save is refused once it was closed${left ? ' and its view left' : ''}`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await keepCopied(page);
        const { asked, answer } = await refuse(page, 'POST', 'v2/task-changes');
        await page.goto(`/tasks-next/_/descendants/status?task=${TASK}`);
        const title = editor(page).getByRole('textbox', { name: 'Title', exact: true });
        await expect(title).toHaveValue('Write the report');
        await title.fill('Write the final report');
        await editor(page).getByRole('textbox', { name: 'Estimate' }).fill('3h');
        await editor(page).getByRole('button', { name: 'Save', exact: true }).click();
        await asked;
        await editor(page).getByRole('button', { name: 'Cancel', exact: true }).click();
        await expect(editor(page)).toBeHidden();
        if (left) {
            await leave(page);
        }
        answer();
        await expectToCopy(
            page,
            notice(page, 'Could not save "Write the final report": No room for it.'),
            '---\ntask:\n    status:\n        kind: todo\n    estimate: 3h\n---\n\n# Write the final report\n\nAsk for the figures.\n',
        );
    });
}

test('keeps what was typed in the editor left open where a save is refused, with nothing to copy', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const { asked, answer } = await refuse(page, 'POST', 'v2/task-changes');
    await page.goto(`/tasks-next/_/descendants/status?task=${TASK}`);
    const title = editor(page).getByRole('textbox', { name: 'Title', exact: true });
    await expect(title).toHaveValue('Write the report');
    await title.fill('Write the final report');
    await editor(page).getByRole('button', { name: 'Save', exact: true }).click();
    await asked;
    answer();
    const told = notice(page, 'Could not save "Write the final report": No room for it.');
    await expect(told).toBeVisible();
    await expect(told.getByRole('button', { name: 'Copy' })).toHaveCount(0);
    await expect(title).toHaveValue('Write the final report');
});

// The app's own dialog, which stays for the next draft.
test('gives what a new task held where it is refused once its dialog was closed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await keepCopied(page);
    const { asked, answer } = await refuse(page, 'POST', 'v2/tasks');
    await page.goto('/note/ideas.md');
    await page.getByRole('listitem').filter({ hasText: /^Add$/ }).first().click();
    await page.getByRole('listitem').filter({ hasText: /^New task$/ }).first().click();
    await editor(page).getByRole('textbox', { name: 'Title', exact: true }).fill('Book the room');
    await editor(page).getByRole('button', { name: 'Create', exact: true }).click();
    await asked;
    await editor(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(editor(page)).toBeHidden();
    answer();
    await expectToCopy(
        page,
        notice(page, 'Failed to create task: No room for it.'),
        '---\ntask:\n    status:\n        kind: backlog\n---\n\n# Book the room\n\n',
    );
});

for (const mode of ['plan', 'schedule']) {
    test(`says of the ${mode} left that a change was refused`, async ({ context, page }) => {
        await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
        await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        const { asked, answer } = await refuse(page, 'POST', 'v2/plan-changes');
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        await page.getByRole('button', { name: 'Collect undone' }).click();
        await asked;
        await leave(page);
        answer();
        await expect(notice(page, 'No room for it.')).toBeVisible();
    });
}

// One notice for all of them, naming each and why, rather than one after another to be closed.
for (const left of [true, false]) {
    test(`says which files were not deleted${left ? ', once they were left' : ''}`, async ({ context, page }) => {
        await mockBackend(context, { ...NOTES, 'plan.md': '# Plan\n', 'other.md': '# Other\n' });
        const { asked, answer } = await refuse(page, 'DELETE', 'notes/ideas.md');
        await page.route(`${API_URL}notes/plan.md`, (route) => route.request().method() === 'DELETE'
            ? route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' })
            : route.fallback());
        await page.goto('/files/notes');
        await page.locator('.file-table thead').getByRole('checkbox').check();
        await page.getByRole('button', { name: 'Delete the selected files' }).click();
        await asked;
        if (left) {
            await push(page, '/calendar');
            await expect(page).toHaveTitle(/^Calendar /);
        }
        answer();
        const told = page.locator('.v-snackbar').filter({ hasText: 'Could not delete' });
        await expect(told).toContainText(/Could not delete (ideas\.md, plan\.md|plan\.md, ideas\.md): No room for it\./);
        if (left) {
            await told.getByRole('button', { name: 'Close' }).click();
            await expect(told).toHaveCount(0);
        }
    });
}
