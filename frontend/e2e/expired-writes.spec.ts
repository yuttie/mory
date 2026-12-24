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
