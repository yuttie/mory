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

// Once the view is drawn, which reads it.
async function failListing(page: Page): Promise<void> {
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
