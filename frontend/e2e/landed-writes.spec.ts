import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

test.use({ viewport: { width: 2800, height: 900 }, timezoneId: 'Asia/Tokyo' });

// What was asked for and made, where only the read after it fails: the connection lost in between, or
// moried restarted. Told as not made, it would be asked for again.
const ALPHA = uuid(1);
const BETA = uuid(2);
const task = (title: string) => `---\ntask:\n    status: {kind: todo}\n---\n\n# ${title}\n`;
const NOTES = {
    [`.tasks/${ALPHA}.md`]: task('Alpha'),
    [`.tasks/${BETA}.md`]: task('Beta'),
    '.mory/plans/2026-10.yaml': `2026-10-05:\n    - task: ${ALPHA}\n`,
};
// 10:00 on 2026-10-05 in Tokyo.
const MORNING = new Date('2026-10-05T01:00:00Z');

// Once the view has loaded: a listing it still waits for would fail with those after the write, and be
// told as a failure of its own.
async function failListing(page: Page): Promise<void> {
    await expect(page.getByRole('progressbar')).toHaveCount(0);
    await page.route(`${API_URL}v2/entries*`, (route) => route.fulfill({ status: 500, body: '' }));
}

function notice(page: Page, text: string): Locator {
    return page.locator('.v-snackbar').filter({ hasText: text });
}

function editor(page: Page): Locator {
    return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
}

test('says that a task dropped on a status has it, though the list was not refreshed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const card = page.locator('.status-view .task-list-item', { hasText: 'Alpha' });
    await card.click({ trial: true });
    await failListing(page);
    const from = (await card.boundingBox())!;
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + from.width / 2 + 80, from.y + from.height / 2 + 80, { steps: 5 });
    await expect(page.locator('.sortable-fallback')).toBeVisible();
    const column = page.locator('.status-view .group').filter({ has: page.locator('.task-group-title', { hasText: /^In progress$/ }) });
    const to = (await column.boundingBox())!;
    await page.mouse.move(to.x + to.width / 2, to.y + 100, { steps: 10 });
    await expect(column).toHaveCSS('outline-style', 'solid');
    const list = (await column.locator('.task-list').boundingBox())!;
    await page.mouse.move(list.x + list.width / 2, list.y + list.height / 2, { steps: 10 });
    await page.mouse.up();
    await expect(notice(page, 'Moved "Alpha" to In progress, but the task list could not be refreshed')).toBeVisible();
    await expect(page.getByText('Could not move')).toHaveCount(0);
    expect(repository.taskChanges).toHaveLength(1);
});

test('closes the editor of a task deleted, though the list was not refreshed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ALPHA}`);
    await expect(editor(page).getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Alpha');
    await failListing(page);
    await editor(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ALPHA}.md`]);
    await expect(editor(page)).toBeHidden();
    await expect(page.locator('.status-view')).not.toContainText('Alpha');
    await expect(page.locator('.v-snackbar')).toHaveCount(0);
});

test('shows a task moved where it went, though the list was not refreshed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ALPHA}`);
    await expect(editor(page).getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Alpha');
    await failListing(page);
    await editor(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Beta' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await expect.poll(() => repository.moves.length).toBe(1);
    await expect(page.locator('.task-tree-container').getByRole('treeitem', { name: 'Beta' })).toHaveAttribute('aria-expanded', 'true');
    await expect(page.locator('.v-snackbar')).toHaveCount(0);
});

test('names no task as not deleted that was, though the list was not refreshed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/files/tasks');
    await expect(page.locator('.file-table tbody tr')).toHaveCount(2);
    await failListing(page);
    await page.locator('.file-table thead').getByRole('checkbox').check();
    await page.getByRole('button', { name: 'Delete the selected files' }).click();
    await expect.poll(() => repository.deletes.length).toBe(2);
    await expect(page.locator('.file-table tbody tr').filter({ hasText: /Alpha|Beta/ })).toHaveCount(0);
    await expect(page.locator('.v-snackbar')).toHaveCount(0);
});

for (const mode of ['plan', 'schedule']) {
    test(`says that a task was completed from the ${mode}, though the list was not refreshed`, async ({ context, page }) => {
        await page.clock.setFixedTime(MORNING);
        const repository = await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        if (mode === 'plan') {
            await page.locator('.plan-entry').click();
        }
        await expect(page.getByText('Complete task')).toBeVisible();
        await failListing(page);
        await page.getByText('Complete task').click();
        await expect(page.getByRole('alert').filter({ hasText: 'The change was made, but the task list could not be refreshed' })).toBeVisible();
        expect(repository.taskChanges).toEqual([{ path: `.tasks/${ALPHA}.md`, change: { status: expect.objectContaining({ kind: 'done' }) } }]);
    });
}

// The month is read again after each change of it, which is what fails here.
async function failPlans(page: Page): Promise<void> {
    await page.route(`${API_URL}v2/files/.mory/plans/**`, (route) => route.fulfill({ status: 500, body: '' }));
}

for (const mode of ['plan', 'schedule']) {
    test(`closes the ${mode}'s dialog on work logged, though the plan could not be read again`, async ({ context, page }) => {
        await page.clock.setFixedTime(MORNING);
        const repository = await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        await expect(page.locator('.plan-entry, .planned-entry')).toContainText('Alpha');
        await page.getByRole('button', { name: 'Log work' }).first().click();
        const dialog = page.getByRole('dialog');
        await dialog.getByRole('combobox', { name: 'Task worked on' }).click();
        await page.getByRole('option', { name: 'Beta', exact: true }).click();
        await failPlans(page);
        await dialog.getByRole('button', { name: 'Log work' }).click();
        await expect(dialog).toBeHidden();
        await expect(page.getByRole('alert').filter({ hasText: 'The change was made, but the day plans could not be refreshed: 2026-10: ' })).toBeVisible();
        expect(repository.planChanges).toHaveLength(1);
    });

    test(`completes a task from the ${mode} whose work was recorded, though the plan could not be read again`, async ({ context, page }) => {
        await page.clock.setFixedTime(MORNING);
        const repository = await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        if (mode === 'plan') {
            await page.locator('.plan-entry').click();
        }
        await expect(page.getByText('Complete task')).toBeVisible();
        await failPlans(page);
        await page.getByText('Complete task').click();
        await expect.poll(() => repository.taskChanges).toEqual([{ path: `.tasks/${ALPHA}.md`, change: { status: expect.objectContaining({ kind: 'done' }) } }]);
        await expect(page.getByRole('alert').filter({ hasText: 'The change was made, but the day plans could not be refreshed: 2026-10: ' })).toBeVisible();
        expect(repository.planChanges).toHaveLength(1);
    });
}

// A month with one imported event.
async function openCalendar(page: Page): Promise<void> {
    await page.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
        calendars: [{ id: 'work', name: 'Work', error: null }],
        events: [{ calendar: 'work', uid: 'sync@example.com', recurrence_id: '2026-10-07', name: 'Sync', start: '2026-10-07' }],
        series: { 'sync@example.com': { name: 'Sync', start: '2026-10-07' } },
        truncated: false,
    } }));
    await page.goto('/calendar/month/2026/10/07');
}

async function convert(page: Page): Promise<void> {
    await page.getByText('Sync').first().click();
    await page.getByRole('button', { name: 'Convert to note' }).click();
}

// Drawn afresh, as Firefox opens the popup again on the converted event only then.
async function expectConverted(page: Page, path: string): Promise<void> {
    await page.reload();
    await page.getByText('Sync').first().click();
    await expect(page.getByRole('link', { name: path })).toBeVisible();
}

// The event is drawn as imported until the listing shows the note, so its button is there to be
// pressed again, from the calendar left and come back to as well.
test('converts an event once, though the calendar was not refreshed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let asked = 0;
    page.on('request', (request) => {
        asked += request.method() === 'PUT' ? 1 : 0;
    });
    await openCalendar(page);
    await expect(page.getByText('Sync').first()).toBeVisible();
    await failListing(page);
    await convert(page);
    await expect(notice(page, 'Converted "Sync" to a note, but the calendar could not be refreshed')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Convert to note' })).toBeHidden();

    await page.evaluate(() => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        const router = app.__vue_app__.config.globalProperties.$router;
        return router.push('/files').then(() => router.push('/calendar/month/2026/10/07'));
    });
    await expect(page.getByText('Sync').first()).toBeVisible();
    await convert(page);
    await expect(page.getByRole('button', { name: 'Convert to note' })).toBeHidden();
    expect(asked).toBe(2);
    expect(repository.writes).toHaveLength(1);
    await page.unroute(`${API_URL}v2/entries*`);
    await expectConverted(page, repository.writes[0].path);
});

// Nobody knows whether it was made, so it is told as failed, and tried again finds it there.
test('converts an event once, though the answer of the first try was lost', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openCalendar(page);
    await expect(page.getByText('Sync').first()).toBeVisible();
    let lost = false;
    await page.route(`${API_URL}notes/.events/**`, async (route) => {
        if (lost) {
            await route.fallback();
            return;
        }
        lost = true;
        const request = route.request();
        await page.evaluate(([url, body]) => fetch(url, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body }), [request.url(), request.postData()!]);
        await route.abort();
    });
    await convert(page);
    await expect(notice(page, 'Could not convert "Sync"')).toBeVisible();
    expect(repository.writes).toHaveLength(1);
    await page.getByRole('button', { name: 'Convert to note' }).click();
    await expect(page.getByRole('button', { name: 'Convert to note' })).toBeHidden();
    expect(repository.writes).toHaveLength(1);
    await expectConverted(page, repository.writes[0].path);
});

// As Quick add does of an outline: moried refuses a task already there.
test('adds a task typed into the plan once, though the answer of the first try was lost', async ({ context, page }) => {
    await page.clock.setFixedTime(MORNING);
    const repository = await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
    await page.goto('/tasks-next/_/descendants/plan');
    let lost = false;
    await page.route(`${API_URL}v2/tasks`, async (route) => {
        if (lost) {
            await route.fallback();
            return;
        }
        lost = true;
        const request = route.request();
        await page.evaluate(([url, body]) => fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body }), [request.url(), request.postData()!]);
        await route.abort();
    });
    const adding = page.locator('.candidate-add');
    const field = adding.getByRole('textbox');
    await field.fill('Ask for a quote [2h]');
    await field.press('Enter');
    await expect(adding).toContainText('Network Error');
    await expect(field).toHaveValue('Ask for a quote [2h]');
    await field.press('Enter');
    await expect(adding).toContainText('already exists');
    expect(repository.taskCreations).toHaveLength(1);

    // Another task is another name.
    await field.fill('Ask for a second quote');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    expect(repository.taskCreations).toHaveLength(2);
});
