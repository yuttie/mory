import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

const PROJECT = uuid(1);
const NOTES = {
    [`.tasks/${PROJECT}.md`]: ['---', 'task:', '  status:', '    kind: todo', '---', '', '# Project', ''].join('\n'),
};

function outline(page: Page): Locator {
    return page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
}

async function open(page: Page): Promise<void> {
    await page.locator('.item-view .v-toolbar').getByTitle('Quick add', { exact: true }).click();
    await expect(outline(page).getByRole('button', { name: 'Under: Project' })).toBeVisible();
}

// Which of the side pane's tabs is selected, and that its pane is the one shown.
async function showing(page: Page, name: 'Preview' | 'Syntax'): Promise<void> {
    const tab = outline(page).getByRole('tab', { name, exact: true });
    await expect(tab).toHaveAttribute('aria-selected', 'true');
    await expect(outline(page).getByRole('tabpanel', { name, exact: true })).toBeVisible();
}

// The syntax is there to look up before the first task is typed, and the preview takes over once
// one is, but only once: a tab picked after that stays, and what is typed still goes to the outline.
test('keeps the side pane on the tab picked while the outline is typed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await open(page);
    const editor = outline(page).locator('.cm-content');
    await showing(page, 'Syntax');

    await editor.click();
    await page.keyboard.type('- First');
    await showing(page, 'Preview');

    await outline(page).getByRole('tab', { name: 'Syntax', exact: true }).click();
    await page.keyboard.type(' task');
    await showing(page, 'Syntax');
    await expect(editor).toBeFocused();
    await expect(editor).toHaveText('- First task');
    await expect(outline(page).getByRole('button', { name: 'Add 1 task' })).toBeVisible();

    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await expect(outline(page).getByRole('button', { name: 'Add tasks' })).toBeDisabled();
    await page.keyboard.type('- Second');
    await expect(outline(page).getByRole('button', { name: 'Add 1 task' })).toBeVisible();
    await showing(page, 'Syntax');

    // Every opening is a new outline, which starts on the syntax again.
    await outline(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(outline(page)).toBeHidden();
    await open(page);
    await showing(page, 'Syntax');
    await expect(editor).toHaveText('');
    await editor.click();
    await page.keyboard.type('- Third');
    await showing(page, 'Preview');
});

// moried made the tasks, so a listing that cannot be fetched after it is no failure to make them:
// the outline is not offered to be added again, which would make each of them a second time.
test('adds an outline whose tasks the listing could not show yet', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await open(page);
    await page.route(`${API_URL}v2/entries**`, (route) => repository.taskCreations.length > 0
        ? route.fulfill({ status: 500, json: {} })
        : route.fallback());
    await outline(page).locator('.cm-content').click();
    await page.keyboard.insertText('First\nSecond');
    await outline(page).getByRole('button', { name: 'Add 2 tasks' }).click();

    await expect(page.locator('.v-snackbar').filter({ hasText: 'Added 2 tasks, but the task list could not be refreshed' })).toBeVisible();
    await expect(outline(page)).toBeHidden();
    expect(repository.taskCreations).toHaveLength(1);
});

// An Add whose answer is lost may have made the outline all the same, as one moried made before a
// proxy gave up on it. Added again, it asks for the same tasks, which moried refuses as already
// there rather than make each of them a second time.
test('asks for the same tasks when an outline is added again', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const asked: string[][] = [];
    await page.route(`${API_URL}v2/tasks`, async (route) => {
        const { tasks } = route.request().postDataJSON() as { tasks: { path: string }[] };
        asked.push(tasks.map(({ path }) => path));
        await (asked.length === 1 ? route.fulfill({ status: 502, json: {} }) : route.fallback());
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await open(page);
    await outline(page).locator('.cm-content').click();
    await page.keyboard.insertText('First\n  Under it');
    const add = outline(page).getByRole('button', { name: 'Add 2 tasks' });
    await add.click();
    await expect(outline(page).getByText('Could not add the 2 tasks')).toBeVisible();

    await add.click();
    await expect(outline(page)).toBeHidden();
    expect(asked).toHaveLength(2);
    expect(asked[1]).toEqual(asked[0]);
    expect(repository.taskCreations.map((tasks) => tasks.map(({ path }) => path))).toEqual([asked[0]]);
});
