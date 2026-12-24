import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';
import type { Repository } from './backend';
import { expireSession, logIn } from './session';

// A session found expired by a write: its reader pressed the button for it, so it is asked for again
// by itself once they have logged in, and what they had open is as they left it.
const TASK = uuid(1);
const NOTES = {
    'ideas.md': '# Ideas\n',
    'plan.md': '# Plan\n',
    '.mory/ai-actions.toml': '[fix]\nname = "Fix"\nprompt = "Fix {{input}}"\n',
    [`.tasks/${TASK}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Write the report\n\nAsk for the figures.\n',
    '.mory/plans/2026-10.yaml': `2026-10-04:\n    - task: ${TASK}\n`,
};

function taskEditor(page: Page): Locator {
    return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
}

const WRITES: {
    of: string;
    at: string;
    // Up to the press that asks for the write, before which the session has expired.
    prepare?: (page: Page) => Promise<void>;
    press: (page: Page) => Promise<unknown>;
    // What moried was given, in as few words as tell it, once for each time.
    given: (repository: Repository) => unknown;
    wanted: unknown;
}[] = [
    {
        of: 'a note',
        at: '/note/ideas.md',
        prepare: async (page) => {
            await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
            await page.locator('.cm-content').click();
            await page.keyboard.press('ControlOrMeta+End');
            await page.keyboard.insertText('typed');
        },
        press: (page) => page.keyboard.press('Control+s'),
        given: ({ writes }) => writes,
        wanted: [{ path: 'ideas.md', content: expect.stringContaining('typed') }],
    },
    {
        of: 'the name of a note',
        at: '/note/ideas.md',
        prepare: async (page) => {
            await page.getByRole('button', { name: 'Rename' }).click();
            await page.getByRole('dialog').getByRole('textbox').fill('thoughts.md');
            await expect(page.getByRole('dialog').getByRole('button', { name: 'Rename' })).toBeEnabled();
        },
        press: (page) => page.getByRole('dialog').getByRole('button', { name: 'Rename' }).click(),
        given: ({ renames }) => renames,
        wanted: [{ from: 'ideas.md', to: 'thoughts.md' }],
    },
    {
        of: 'the place of a note',
        at: '/note/ideas.md',
        prepare: async (page) => {
            await page.getByRole('button', { name: 'Move' }).click();
            await page.getByRole('dialog').getByText('Plan', { exact: true }).click();
            await expect(page.getByRole('dialog').getByRole('button', { name: 'Move Here' })).toBeEnabled();
        },
        press: (page) => page.getByRole('dialog').getByRole('button', { name: 'Move Here' }).click(),
        given: ({ moves }) => moves,
        wanted: [[{ from: 'ideas.md', to: 'plan/ideas.md' }]],
    },
    {
        of: 'files deleted',
        at: '/files/notes',
        prepare: (page) => page.locator('.file-table thead').getByRole('checkbox').check(),
        press: (page) => page.getByRole('button', { name: 'Delete the selected files' }).click(),
        given: ({ deletes }) => [...deletes].sort(),
        wanted: ['ideas.md', 'plan.md'],
    },
    {
        of: 'a task in its editor',
        at: `/tasks-next/_/descendants/status?task=${TASK}`,
        prepare: async (page) => {
            const title = taskEditor(page).getByRole('textbox', { name: 'Title', exact: true });
            await expect(title).toHaveValue('Write the report');
            await title.fill('Write the final report');
        },
        press: (page) => taskEditor(page).getByRole('button', { name: 'Save & Close', exact: true }).click(),
        given: ({ taskChanges }) => taskChanges.map(({ change }) => change),
        wanted: [{ title: 'Write the final report' }],
    },
    {
        of: 'a task made',
        at: '/tasks-next/_/descendants/status',
        prepare: async (page) => {
            await page.getByRole('button', { name: 'Add', exact: true }).click();
            await taskEditor(page).getByRole('textbox', { name: 'Title', exact: true }).fill('Book the room');
        },
        press: (page) => taskEditor(page).getByRole('button', { name: 'Create', exact: true }).click(),
        given: ({ taskCreations }) => taskCreations.map((tasks) => tasks.map(({ task }) => task.title)),
        wanted: [['Book the room']],
    },
    {
        of: 'a task completed in the plan',
        at: '/tasks-next/_/descendants/plan',
        prepare: (page) => page.locator('.plan-entry').click(),
        press: (page) => page.getByText('Complete task').click(),
        given: ({ taskChanges }) => taskChanges.map(({ change }) => change.status?.kind),
        wanted: ['done'],
    },
    {
        of: 'a task typed into the plan',
        at: '/tasks-next/_/descendants/plan',
        prepare: async (page) => {
            await expect(page.locator('.plan-entry')).toBeVisible();
            await page.locator('.candidate-add').getByRole('textbox').fill('Ask for a quote [2h]');
        },
        press: (page) => page.locator('.candidate-add').getByRole('textbox').press('Enter'),
        given: ({ taskCreations }) => taskCreations.map((tasks) => tasks.map(({ task }) => task.title)),
        wanted: [['Ask for a quote']],
    },
    {
        of: 'a task taken off its day',
        at: '/tasks-next/_/descendants/schedule',
        prepare: (page) => expect(page.getByRole('button', { name: 'Remove', exact: true })).toBeVisible(),
        press: (page) => page.getByRole('button', { name: 'Remove', exact: true }).click(),
        given: ({ planChanges }) => planChanges.length,
        wanted: 1,
    },
    {
        of: 'an imported event made a note',
        at: '/calendar/month/2026/10/07',
        prepare: (page) => page.getByText('Sync').first().click(),
        press: (page) => page.getByRole('button', { name: 'Convert to note' }).click(),
        given: ({ writes }) => writes.map(({ content }) => content.includes('sync@example.com')),
        wanted: [true],
    },
];
for (const { of, at, prepare, press, given, wanted } of WRITES) {
    test(`writes ${of} once the reader has logged in again`, async ({ context, page }) => {
        await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
        const repository = await mockBackend(context, NOTES, { zone: 'Asia/Tokyo' });
        await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
            calendars: [{ id: 'work', name: 'Work', error: null }],
            events: [{ calendar: 'work', uid: 'sync@example.com', recurrence_id: '2026-10-07', name: 'Sync', start: '2026-10-07' }],
            series: { 'sync@example.com': { name: 'Sync', start: '2026-10-07' } },
            truncated: false,
        } }));
        await page.goto(at);
        await prepare?.(page);
        await expireSession(page);
        await press(page);
        await logIn(page);
        await expect.poll(() => given(repository)).toEqual(wanted);
        // Not asked for twice either.
        await page.waitForTimeout(300);
        expect(given(repository)).toEqual(wanted);
    });
}

// The settings read the file again before they change it, or have read it whole to write it.
const SETTINGS: { of: string; tab: string; path: string; change: (panel: Locator, page: Page) => Promise<void>; wanted: string }[] = [
    {
        of: 'the status colours',
        tab: 'Tasks',
        path: '.mory/tasks.yaml',
        change: async (panel) => {
            await panel.getByRole('textbox', { name: 'To do' }).fill('#123456');
            await panel.getByRole('button', { name: 'Save colours' }).click();
        },
        wanted: '#123456',
    },
    {
        of: 'the assessment prompt',
        tab: 'Task Assessment',
        path: '.mory/task-assessment.md',
        change: async (panel) => {
            await panel.getByRole('textbox', { name: 'Prompt' }).fill('Say how clear the task is.');
            await panel.getByRole('button', { name: 'Save prompt' }).click();
        },
        wanted: 'Say how clear the task is.',
    },
    {
        of: 'the alarms',
        tab: 'Calendars',
        path: '.mory/calendars.yaml',
        change: async (panel, page) => {
            await panel.locator('.v-combobox').first().click();
            await page.keyboard.type('-10m');
            await page.keyboard.press('Enter');
            await panel.getByRole('button', { name: 'Save alarms' }).click();
        },
        wanted: '-10m',
    },
    {
        of: 'an AI action',
        tab: 'AI Actions',
        path: '.mory/ai-actions.toml',
        change: async (panel, page) => {
            await panel.getByRole('button', { name: 'Add', exact: true }).click();
            const dialog = page.getByRole('dialog').filter({ hasText: 'Add AI Action' }).last();
            await dialog.getByRole('textbox', { name: 'Identifier' }).fill('shorten');
            await dialog.getByRole('textbox', { name: 'Display name' }).fill('Shorten');
            await dialog.getByRole('textbox', { name: 'Prompt' }).fill('Shorten {{input}}');
            await dialog.getByRole('button', { name: 'Save', exact: true }).click();
        },
        wanted: 'Shorten {{input}}',
    },
    {
        of: 'the defaults',
        tab: 'General',
        path: '.mory/default_config.yaml',
        change: (panel) => panel.getByRole('button', { name: 'Save to repository' }).click(),
        wanted: '',
    },
];
for (const { of, tab, path, change, wanted } of SETTINGS) {
    test(`writes ${of} once the reader has logged in again, over what the file held`, async ({ context, page }) => {
        const repository = await mockBackend(context, {
            ...NOTES,
            '.mory/tasks.yaml': 'default_lead_time: 5\n',
            '.mory/calendars.yaml': 'task_dates:\n    due_by: red\n',
        });
        await page.goto('/note/ideas.md?config=1');
        const settings = page.getByRole('dialog', { name: 'Config', exact: true });
        await settings.getByRole('tab', { name: tab, exact: true }).click();
        const panel = settings.getByRole('tabpanel', { name: tab, exact: true });
        await expect(panel).toBeVisible();
        await expireSession(page);
        await change(panel, page);
        await logIn(page);
        await expect.poll(() => repository.writes.map((write) => write.path)).toEqual([path]);
        const { content } = repository.writes[0];
        expect(content).toContain(wanted);
        for (const [file, held] of [['.mory/tasks.yaml', 'default_lead_time: 5'], ['.mory/calendars.yaml', 'red'], ['.mory/ai-actions.toml', 'Fix {{input}}']]) {
            if (file === path) {
                expect(content).toContain(held);
            }
        }
        await expect(page.getByText(/status code 401/)).toHaveCount(0);
        await expect(settings).toBeVisible();
    });
}

test('runs an AI action once the reader has logged in again', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    let runs = 0;
    await context.route(`${API_URL}v2/ai-action`, async (route) => {
        runs += 1;
        await route.fulfill({ json: { text: 'Said better' } });
    });
    await page.goto('/note/ideas.md');
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await page.locator('.cm-content').click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.getByTitle('AI Actions').click();
    await expireSession(page);
    await page.getByText('Fix', { exact: true }).click();
    await logIn(page);
    await expect(page.locator('.cm-content')).toHaveText('Said better');
    expect(runs).toBe(1);
});
