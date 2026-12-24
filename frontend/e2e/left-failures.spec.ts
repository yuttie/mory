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
async function refuse(page: Page, method: string, path: string, status = 409): Promise<{ asked: Promise<unknown>; answer: () => void }> {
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
        await route.fulfill({ status, body: 'No room for it.', contentType: 'text/plain' });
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
                    // As a browser takes a moment to.
                    await new Promise((resolve) => setTimeout(resolve, 50));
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

// Only for what was asked: the note read again is for an editor to go on from, and there is none.
test('tells nothing of a task made that could not be read again once the view was left', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await editor(page).getByRole('textbox', { name: 'Title', exact: true }).fill('Book the room');
    let answer = (): void => {};
    const answered = new Promise<void>((resolve) => {
        answer = resolve;
    });
    await page.route(`${API_URL}v2/files/.tasks/**`, async (route) => {
        await answered;
        await route.fulfill({ status: 500, body: '' });
    });
    const asked = page.waitForRequest((request) => request.url().startsWith(`${API_URL}v2/files/.tasks/`));
    await editor(page).getByRole('button', { name: 'Create', exact: true }).click();
    await asked;
    expect(repository.taskCreations).toHaveLength(1);
    await editor(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(editor(page)).toBeHidden();
    await leave(page);
    const failed = page.waitForResponse((response) => response.url().startsWith(`${API_URL}v2/files/.tasks/`));
    answer();
    await failed;
    await page.waitForTimeout(300);
    await expect(page.locator('.v-snackbar')).toHaveCount(0);
});

for (const [mode, view] of [['plan', 'Plan'], ['schedule', 'Schedule']]) {
    test(`says of the ${mode} left that a change was refused`, async ({ context, page }) => {
        await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
        await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        const { asked, answer } = await refuse(page, 'POST', 'v2/plan-changes');
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        await page.getByRole('button', { name: 'Collect undone' }).click();
        await asked;
        await leave(page);
        answer();
        await expect(notice(page, `From the ${view} view, left meanwhile: `)).toContainText('No room for it.');
    });
}

// What is said of a task in a view that shows it calls it no more than "this task", or "its status".
const PLANNED: { of: string; mode: string; view: string; change: (page: Page) => Promise<void>; refused: [path: string, status: number]; told: string }[] = [
    {
        of: 'the plan left which task was not completed',
        mode: 'plan',
        view: 'Plan',
        change: async (page) => {
            await page.locator('.plan-entry').click();
            await page.getByText('Complete task').click();
        },
        refused: ['v2/task-changes', 412],
        told: 'Its status was changed elsewhere since this was drawn',
    },
    {
        of: 'the plan left whose estimate was not changed',
        mode: 'plan',
        view: 'Plan',
        change: async (page) => {
            await page.locator('.plan-entry').click();
            await page.getByRole('textbox', { name: 'Estimate of the work left' }).fill('3h');
            await page.getByRole('button', { name: 'Set', exact: true }).click();
        },
        refused: ['v2/task-changes', 412],
        told: 'Its estimate was changed elsewhere since this was drawn',
    },
    {
        of: 'the schedule left which task was not completed',
        mode: 'schedule',
        view: 'Schedule',
        change: (page) => page.getByRole('button', { name: 'Complete task' }).click(),
        refused: ['v2/task-changes', 412],
        told: 'Its status was changed elsewhere since this was drawn',
    },
    {
        of: 'the schedule left which task was not taken off its day',
        mode: 'schedule',
        view: 'Schedule',
        change: (page) => page.getByRole('button', { name: 'Remove', exact: true }).click(),
        refused: ['v2/plan-changes', 409],
        told: 'No room for it.',
    },
];
for (const { of, mode, view, change, refused: [path, status], told } of PLANNED) {
    test(`says of ${of}`, async ({ context, page }) => {
        await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
        await mockBackend(context, { ...NOTES, '.mory/plans/2026-10.yaml': `2026-10-04:\n    - task: ${TASK}\n` }, { zone: 'Asia/Tokyo' });
        const { asked, answer } = await refuse(page, 'POST', path, status);
        await page.goto(`/tasks-next/_/descendants/${mode}`);
        await change(page);
        await asked;
        await leave(page);
        answer();
        await expect(notice(page, `From the ${view} view, left meanwhile, about "Write the report": `)).toContainText(told);
    });
}

test('gives the task typed into the plan left that was not added', async ({ context, page }) => {
    await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
    await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
    await keepCopied(page);
    const { asked, answer } = await refuse(page, 'POST', 'v2/tasks');
    await page.goto('/tasks-next/_/descendants/plan');
    const field = page.locator('.candidate-add').getByRole('textbox');
    await field.fill('Ask for a quote [2h]');
    await field.press('Enter');
    await asked;
    await leave(page);
    answer();
    await expectToCopy(page, notice(page, 'Could not add "Ask for a quote": No room for it.'), 'Ask for a quote [2h]');
});

test('says of the calendar left which event was not made a note', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
        calendars: [{ id: 'work', name: 'Work', error: null }],
        events: [{ calendar: 'work', uid: 'sync@example.com', recurrence_id: '2026-10-07', name: 'Sync', start: '2026-10-07' }],
        series: { 'sync@example.com': { name: 'Sync', start: '2026-10-07' } },
        truncated: false,
    } }));
    let answer = (): void => {};
    const answered = new Promise<void>((resolve) => {
        answer = resolve;
    });
    await page.route(`${API_URL}notes/.events/**`, async (route) => {
        await answered;
        await route.fulfill({ status: 409, body: 'No room for it.', contentType: 'text/plain' });
    });
    await page.goto('/calendar/month/2026/10/07');
    await page.getByText('Sync').first().click();
    const asked = page.waitForRequest((request) => request.method() === 'PUT');
    await page.getByRole('button', { name: 'Convert to note' }).click();
    await asked;
    await leave(page);
    answer();
    await expect(notice(page, 'Could not convert "Sync"')).toBeVisible();
});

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

// The settings are in a dialog, which closes while a save runs as at any other time.
const SETTINGS: { of: string; tab: string; path: string; change: (panel: Locator, page: Page) => Promise<void>; told: string; typed?: string }[] = [
    {
        of: 'the status colours',
        tab: 'Tasks',
        path: 'notes/.mory/tasks.yaml',
        change: async (panel) => {
            await panel.getByRole('textbox', { name: 'To do' }).fill('#123456');
            await panel.getByRole('button', { name: 'Save colours' }).click();
        },
        told: 'Could not save .mory/tasks.yaml',
    },
    {
        of: 'the assessment prompt',
        tab: 'Task Assessment',
        path: 'notes/.mory/task-assessment.md',
        change: async (panel) => {
            await panel.getByRole('textbox', { name: 'Prompt' }).fill('Say how clear the task is.');
            await panel.getByRole('button', { name: 'Save prompt' }).click();
        },
        told: 'Could not save .mory/task-assessment.md',
        typed: 'Say how clear the task is.',
    },
    {
        of: 'the alarms',
        tab: 'Calendars',
        path: 'notes/.mory/calendars.yaml',
        change: async (panel, page) => {
            const field = panel.locator('.v-combobox').first();
            await field.click();
            await page.keyboard.type('-10m');
            await page.keyboard.press('Enter');
            await panel.getByRole('button', { name: 'Save alarms' }).click();
        },
        told: 'Could not save .mory/calendars.yaml',
    },
    {
        of: 'an AI action',
        tab: 'AI Actions',
        path: 'notes/.mory/ai-actions.toml',
        change: async (panel, page) => {
            await panel.getByRole('button', { name: 'Add', exact: true }).click();
            const dialog = page.getByRole('dialog').filter({ hasText: 'Add AI Action' }).last();
            await dialog.getByRole('textbox', { name: 'Identifier' }).fill('shorten');
            await dialog.getByRole('textbox', { name: 'Display name' }).fill('Shorten');
            await dialog.getByRole('textbox', { name: 'Prompt' }).fill('Shorten {{input}}');
            await dialog.getByRole('button', { name: 'Save', exact: true }).click();
            await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
        },
        told: 'Failed to save AI Actions',
        typed: 'Shorten {{input}}',
    },
    {
        of: 'the defaults',
        tab: 'General',
        path: 'notes/.mory/default_config.yaml',
        change: async (panel) => {
            await panel.getByRole('button', { name: 'Save to repository' }).click();
        },
        told: 'Could not save .mory/default_config.yaml',
    },
];
for (const { of, tab, path, change, told, typed } of SETTINGS) {
    test(`says of the settings closed that a save of ${of} was refused`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await keepCopied(page);
        const { asked, answer } = await refuse(page, 'PUT', path);
        await page.goto('/note/ideas.md?config=1');
        const settings = page.getByRole('dialog', { name: 'Config', exact: true });
        await settings.getByRole('tab', { name: tab, exact: true }).click();
        await change(settings.getByRole('tabpanel', { name: tab, exact: true }), page);
        await asked;
        await settings.getByRole('button', { name: 'Close Config' }).click();
        await expect(settings).toBeHidden();
        answer();
        if (typed === undefined) {
            await expect(notice(page, told)).toBeVisible();
        }
        else {
            await expectToCopy(page, notice(page, told), typed);
        }
    });
}

test('says of the task view left that a search was not saved, and gives what it searched for', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await keepCopied(page);
    const { asked, answer } = await refuse(page, 'PUT', 'notes/.mory/tasks.yaml');
    await page.goto('/tasks-next/_/descendants/status');
    await page.locator('.tree-search input').first().fill('report');
    await page.locator('.tree-search').getByRole('button', { name: /save/i }).first().click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('textbox', { name: 'Name' }).fill('Reports');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await asked;
    await leave(page);
    answer();
    await expectToCopy(page, notice(page, 'Could not save the search "Reports"'), 'report');
});

// Its dialog closes as Run is pressed, so the prompt is nowhere else, whether the note is left or not.
test('gives the prompt of an AI action that was not saved as it ran', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await keepCopied(page);
    await context.route(`${API_URL}v2/ai-action`, (route) => route.fulfill({ json: { text: 'Done' } }));
    const { asked, answer } = await refuse(page, 'PUT', 'notes/.mory/ai-actions.toml');
    await page.goto('/note/new.md?mode=create');
    await page.getByTitle('AI Actions').click();
    await page.getByText(/^Ad hoc/).first().click();
    const dialog = page.getByRole('dialog').filter({ hasText: 'Ad hoc AI Action' });
    await dialog.getByRole('textbox', { name: 'Prompt' }).fill('Say it in a word');
    await dialog.getByLabel('Save as a predefined AI Action').check();
    await dialog.getByRole('textbox', { name: 'Identifier' }).fill('word');
    await dialog.getByRole('textbox', { name: 'Display name' }).fill('In a word');
    await dialog.getByRole('button', { name: 'Run', exact: true }).click();
    await asked;
    answer();
    await expectToCopy(page, notice(page, 'Failed to save the AI Action "In a word"'), 'Say it in a word');
});

// Each notice is the last there is of a text, so none goes unseen with the one before it, which it
// takes the place of between the clicks of a double click.
for (const name of ['Copy', 'Close']) {
    test(`lets go of one notice at a time by a double click on ${name}`, async ({ context, page }) => {
        const other = uuid(2);
        await mockBackend(context, { ...NOTES, [`.tasks/${other}.md`]: NOTES[`.tasks/${TASK}.md`] });
        await keepCopied(page);
        const { answer } = await refuse(page, 'POST', 'v2/task-changes');
        await page.goto('/tasks-next/_/descendants/status');
        // Of one title, so told in the same words.
        for (const [task, estimate] of [[TASK, '1h'], [other, '2h']]) {
            await push(page, `/tasks-next/_/descendants/status?task=${task}`);
            await expect(editor(page).getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Write the report');
            await editor(page).getByRole('textbox', { name: 'Estimate' }).fill(estimate);
            const asked = page.waitForRequest((request) => request.url() === `${API_URL}v2/task-changes`);
            await editor(page).getByRole('button', { name: 'Save', exact: true }).click();
            await asked;
            await editor(page).getByRole('button', { name: 'Cancel', exact: true }).click();
            await expect(editor(page)).toBeHidden();
        }
        let refusals = 0;
        page.on('response', (response) => {
            refusals += response.url() === `${API_URL}v2/task-changes` ? 1 : 0;
        });
        answer();
        // Both are to be told of, in whichever order they were answered.
        await expect.poll(() => refusals).toBe(2);
        const told = notice(page, 'Could not save "Write the report": No room for it.');
        const button = told.getByRole('button', { name, exact: true });
        await button.click({ trial: true });
        const { x, y, width, height } = (await button.boundingBox())!;
        await page.mouse.click(x + width / 2, y + height / 2);
        await page.waitForTimeout(150);
        // `click` with a count of two would send both of them.
        await page.mouse.down({ clickCount: 2 });
        await page.mouse.up({ clickCount: 2 });
        await page.waitForTimeout(150);
        const copied = async () => /estimate: (\dh)/.exec(await page.locator('body').getAttribute('data-copied') ?? '')?.[1];
        const first = await copied();
        await told.getByRole('button', { name: 'Copy' }).click();
        await expect(told).toHaveCount(0);
        const second = await copied();
        expect([first, second].sort()).toEqual(name === 'Copy' ? ['1h', '2h'] : [expect.stringMatching(/^[12]h$/), undefined]);
    });
}
