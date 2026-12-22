import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

test.use({ timezoneId: 'Asia/Tokyo' });

function note(title: string, fields: string[] = []): string {
    return ['---', 'task:', '  status:', '    kind: todo', ...fields, '---', '', `# ${title}`, ''].join('\n');
}

const PROJECT = uuid(1);
const STEP = uuid(2);
// Due today, so Home lists it too.
const ERRAND = uuid(3);

const NOTES = {
    [`.tasks/${PROJECT}.md`]: note('Project'),
    [`.tasks/${PROJECT}/${STEP}.md`]: note('Step'),
    [`.tasks/${ERRAND}.md`]: note('Errand', ['  deadline: 2026-10-04']),
};

// The editor's dialog, told apart from the parent picker that opens over it.
function dialog(page: Page): Locator {
    return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
}

function title(page: Page): Locator {
    return dialog(page).getByRole('textbox', { name: 'Title', exact: true });
}

// The bar the dialog shows while a save runs, until the editor has read the saved note again.
function saving(page: Page): Locator {
    return dialog(page).locator('.v-overlay__content > .v-progress-linear');
}

// Holds each POST to `path` back until the function it resolves to is called, as a slow connection
// would, before the mock backend takes it.
async function hold(page: Page, path: string): Promise<() => void> {
    let release = () => {};
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}${path}`, async (route) => {
        if (route.request().method() === 'POST') {
            await released;
        }
        await route.fallback();
    });
    return release;
}

// Open. Vuetify takes a dialog for the one on top, which Escape closes, a moment after it opens,
// and an Escape pressed before then does nothing; its opening transition outlasts that moment. The
// transition starts only a frame or two after the dialog does, so no animation running is no sign
// it has ended: the focus Vuetify moves into the dialog once it has is.
async function opened(page: Page): Promise<void> {
    const content = page.locator('.v-overlay__content').filter({ has: page.locator('.task-editor-next') });
    await expect.poll(() => content.evaluate((element) => element.contains(document.activeElement) && element.getAnimations().length === 0)).toBe(true);
}

function row(page: Page, name: string): Locator {
    return page.locator('.task-tree-container').getByRole('treeitem', { name });
}

// By its own title, rather than the titles of the tasks above it that an item shows too.
function listed(page: Page, title: string): Locator {
    return page.locator('.status-view .task-list-item').filter({ has: page.locator('.title-text', { hasText: title }) });
}

// The list of the selected node's descendants, with the task open in its editor over it, if any.
function url(selectedNodeId: string, viewMode: string, task?: string): RegExp {
    const query = task === undefined ? '' : `\\?task=${task}`;
    return new RegExp(`/tasks-next/${selectedNodeId}/descendants/${viewMode}${query}$`);
}

test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-10-04T03:00:00Z'));
});

// The list stays behind the editor, and closing it goes back to where it was opened from, so the
// browser's Forward opens it again.
test('opens a task over the list it is in, and closes back to that list', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await listed(page, 'Step').click();
    await expect(page).toHaveURL(url('_', 'status', STEP));
    await expect(title(page)).toHaveValue('Step');
    await expect(page.locator('.app-bar-current')).toHaveText('All tasks');
    // Every item links to the list's own address, and only the task open there is current.
    const current = page.locator('.status-view .task-list-item[aria-current="page"]');
    await expect(current).toHaveCount(1);
    await expect(current.locator('.title-text')).toHaveText('Step');

    await opened(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
    await expect(current).toHaveCount(0);

    await page.goForward();
    await expect(title(page)).toHaveValue('Step');
    await page.goBack();
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
});

// Open still, for the next change, and as a dialog with nothing unsaved in it again.
test('saves a task and stays open on it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('  First step ');

    // Changed, it stays open unless told otherwise.
    await opened(page);
    await page.keyboard.press('Escape');
    await page.waitForTimeout(500);
    // The address first, which a close changes at once, where the field stays while the dialog fades.
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('  First step ');

    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    expect(repository.writes[0].content).toContain('# First step\n');
    await expect(listed(page, 'First step')).toBeVisible();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    // As the note now reads, trimmed as it was saved.
    await expect(title(page)).toHaveValue('First step');
    await expect(save).toBeDisabled();
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));

    await title(page).fill('First step, revised');
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.writes[1].content).toContain('# First step, revised\n');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(save).toBeDisabled();

    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));
});

// Once saved, with nothing typed since, there is nothing left to cancel: the button that closes the
// editor says Close, until something is typed for it to drop. Opened, before any save, it says
// Cancel.
test('says Close rather than Cancel once saved, until something is typed again', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    const actions = dialog(page).locator('.editor-actions');
    const cancel = actions.getByRole('button', { name: 'Cancel', exact: true });
    const close = actions.getByRole('button', { name: 'Close', exact: true });
    await expect(title(page)).toHaveValue('Step');
    await expect(cancel).toHaveText('Cancel');
    await expect(close).toHaveCount(0);

    await title(page).fill('First step');
    await expect(cancel).toBeVisible();
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => repository.writes.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(close).toHaveText('Close');
    await expect(close).toHaveAttribute('title', 'Close');
    await expect(cancel).toHaveCount(0);

    await title(page).fill('First step, revised');
    await expect(cancel).toBeVisible();
    await expect(close).toHaveCount(0);
    await title(page).fill('First step');
    await expect(close).toBeVisible();

    await close.click();
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));
    // Opened again, it has saved nothing yet.
    await listed(page, 'First step').click();
    await expect(title(page)).toHaveValue('First step');
    await expect(cancel).toBeVisible();
    expect(repository.writes).toHaveLength(1);
});

// Closed once written, back to the list it was opened over: by its button, and by Ctrl+Enter from a
// field and from the note's own editor, where the key starts no line.
test('saves a task and closes it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    expect(repository.writes[0].content).toContain('# First step\n');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));
    await expect(listed(page, 'First step')).toBeVisible();

    await listed(page, 'First step').click();
    await title(page).fill('First step, revised');
    await page.keyboard.press('Control+Enter');
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.taskChanges[1]).toEqual({ path: `.tasks/${PROJECT}/${STEP}.md`, change: { title: 'First step, revised' } });
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));

    await listed(page, 'First step, revised').click();
    await dialog(page).locator('.cm-content').click();
    await page.keyboard.type('Ask for the figures.');
    await page.keyboard.press('Control+Enter');
    await expect.poll(() => repository.writes.length).toBe(3);
    expect(repository.taskChanges[2]).toEqual({ path: `.tasks/${PROJECT}/${STEP}.md`, change: { body: 'Ask for the figures.' } });
    await expect(dialog(page)).toBeHidden();
});

// What was typed after Save & Close was pressed is not in the note, and closing would throw it away:
// the editor stays open on it, unsaved, as after a save that leaves it open.
test('stays open on what is typed while a save that closes runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const close = dialog(page).getByRole('button', { name: 'Save & Close', exact: true });
    await close.click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await title(page).fill('First step, revised');

    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toContain('# First step\n');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    // Past the dialog's closing transition, which would keep the field in the page for a moment.
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('First step, revised');
    await expect(close).toBeEnabled();
});

// A tag being typed is held in its field, out of the form, until it is entered or the field loses
// the focus: typed while a save that closes runs, it is no less typed, and closing would throw it
// away. Entered, it is saved with the next press.
test('stays open on a tag being typed while a save that closes runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    const tags = dialog(page).getByRole('combobox', { name: 'Tags' });
    await tags.click();
    await page.keyboard.type('errands');

    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).not.toContain('errands');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    // Past the dialog's closing transition, which would keep the field in the page for a moment.
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(tags).toHaveValue('errands');

    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+Enter');
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.taskChanges[1].change).toEqual({ tags: ['errands'] });
    await expect(dialog(page)).toBeHidden();
});

// As a note is saved: from a field, from the note's own editor, and from the dialog around them,
// which a click between the fields leaves the focus on. With nothing to save the key is still taken
// from the browser, whose Save would offer to save the page.
test('saves a task with Ctrl+S', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    await title(page).fill('First step');
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toContain('# First step\n');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await dialog(page).locator('.cm-content').click();
    await page.keyboard.type('Ask for the figures.');
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.writes[1].content).toContain('Ask for the figures.');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await title(page).fill('First step, revised');
    await dialog(page).getByText('No planned days').click();
    await expect(dialog(page).locator('.v-overlay__content')).toBeFocused();
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(3);
    expect(repository.writes[2].content).toContain('# First step, revised\n');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await page.evaluate(() => {
        window.addEventListener('keydown', (e) => {
            if (e.key === 's') {
                document.body.dataset.saveTaken = String(e.defaultPrevented);
            }
        });
    });
    await page.keyboard.press('Control+s');
    await expect(page.locator('body')).toHaveAttribute('data-save-taken', 'true');
    await page.waitForTimeout(500);
    expect(repository.writes).toHaveLength(3);
});

// A tag typed and not yet entered is held in its field until the field loses the focus, which a
// click on Save takes from it: Ctrl+S found nothing to save. Another task's tag is offered as the
// tag is typed, and a field showing suggestions takes back a focus that went nowhere.
test('saves a tag still being typed with Ctrl+S', async ({ context, page }) => {
    const tagged = ['---', 'tags: [errands]', 'task:', '  status:', '    kind: todo', '---', '', '# Errand', ''].join('\n');
    const repository = await mockBackend(context, { ...NOTES, [`.tasks/${ERRAND}.md`]: tagged });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    await expect(title(page)).toHaveValue('Step');
    const tags = dialog(page).getByRole('combobox', { name: 'Tags' });
    await tags.click();
    await page.keyboard.type('errand');
    await expect(page.locator('.v-overlay--active .v-list-item').filter({ hasText: 'errands' })).toBeVisible();

    await page.keyboard.press('Control+s');

    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toMatch(/^tags:\n\s*- errand$/m);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(tags).toBeFocused();
});

// Written back as it was read, and on one line, where a second would be read back as the note.
test('keeps a title\'s Markdown, on one line', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, [`.tasks/${ERRAND}.md`]: note('Buy *the* `milk`') });
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    await expect(title(page)).toHaveValue('Buy *the* `milk`');
    await title(page).fill('Buy *the* `milk`\nand eggs');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();

    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.taskChanges).toEqual([{ path: `.tasks/${ERRAND}.md`, change: { title: 'Buy *the* `milk` and eggs' } }]);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(title(page)).toHaveValue('Buy *the* `milk` and eggs');
    await expect(save).toBeDisabled();
});

// What was typed after Save was pressed is not in the note, and is still there to save.
test('keeps what is typed while a save runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    // The view writes one save at a time, and would drop a second press.
    await expect(save).toBeDisabled();
    await title(page).fill('First step, revised');
    await expect(save).toBeDisabled();

    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toContain('# First step\n');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(title(page)).toHaveValue('First step, revised');
    await expect(save).toBeEnabled();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(500);
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('First step, revised');
    // Counted from the note as saved, not as it was opened.
    await title(page).fill('First step');
    await expect(save).toBeDisabled();
});

// Closed while its save ran and opened again before it landed, the editor read the note as it
// was: the save is no edit of its own to keep unsaved, and its form takes the note as saved.
test('settles a save in the editor opened again while it ran', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 2000));
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');
    expect(repository.writes).toEqual([]);

    await expect.poll(() => repository.writes.length).toBe(1);
    await expect(title(page)).toHaveValue('First step');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(dialog(page).getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
});

// A save, and a move, hold back the saves and the moves of their own task, which they write to the
// path of: not those of another task opened while they run.
for (const [action, held] of [['save', 'v2/task-changes'], ['move', 'v2/task-moves']] as const) {
    test(`holds back only the task a ${action} is of`, async ({ context, page }) => {
        const repository = await mockBackend(context, NOTES);
        await page.goto('/tasks-next/_/descendants/status');
        // Only the first, which is Errand's.
        let release = () => {};
        const released = new Promise<void>((resolve) => {
            release = resolve;
        });
        let first = true;
        await page.route(`${API_URL}${held}`, async (route) => {
            if (first) {
                first = false;
                await released;
            }
            await route.fallback();
        });
        await listed(page, 'Errand').click();
        await expect(title(page)).toHaveValue('Errand');
        if (action === 'save') {
            await title(page).fill('Errand, revised');
            await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
        }
        else {
            await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
            const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
            await mover.getByRole('treeitem', { name: 'Project' }).click();
            await mover.getByRole('button', { name: 'Move Here' }).click();
        }
        await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
        await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
        await expect(dialog(page)).toBeHidden();

        await listed(page, 'Step').click();
        await expect(title(page)).toHaveValue('Step');
        await title(page).fill('First step');
        await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
        await expect(dialog(page).getByRole('button', { name: 'Change Parent' })).toBeEnabled();
        await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
        await expect.poll(() => repository.taskChanges.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
        await expect(dialog(page)).toBeHidden();

        release();
        await expect.poll(() => repository.taskChanges.length + repository.moves.length).toBe(2);
    });
}

// A move takes the tasks under its task along, which a save meanwhile would write back to the path
// they left.
test('holds back a task under the one a move is of', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    const release = await hold(page, 'v2/task-moves');
    await expect(title(page)).toHaveValue('Project');
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Errand' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();

    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');
    await title(page).fill('First step');
    const close = dialog(page).getByRole('button', { name: 'Save & Close', exact: true });
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await expect(close).toBeDisabled();
    await expect(dialog(page).getByRole('button', { name: 'Change Parent' })).toBeDisabled();
    release();
    await expect.poll(() => repository.moves.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await close.click();
    await expect.poll(() => repository.taskChanges.map(({ path }) => path)).toEqual([`.tasks/${ERRAND}/${PROJECT}/${STEP}.md`]);
    await expect(dialog(page)).toBeHidden();
});

// Opened while Save & Close runs, a dialog over the editor is the next step taken from the task, so
// the editor stays open under it, as the new-task dialog does, typed into or not, and ends as after
// Save: on the note as saved, with nothing left to save.
for (const [button, typed] of [['Add Subtask', true], ['Add Subtask', false], ['Quick Add', true], ['Quick Add', false]] as const) {
    test(`stays open under ${button} opened while Save & Close runs, ${typed ? 'typed into' : 'left empty'}`, async ({ context, page }) => {
        const repository = await mockBackend(context, NOTES);
        await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
        const release = await hold(page, 'v2/task-changes');
        // Told apart by its heading, as a subtask's dialog holds a task editor too.
        const editor = page.getByRole('dialog').filter({ has: page.locator('.editor-title', { hasText: /^Edit task$/ }) });
        const field = editor.getByRole('textbox', { name: 'Title', exact: true });
        await expect(field).toHaveValue('Step');
        await field.fill('First step');
        await editor.getByRole('button', { name: 'Save & Close', exact: true }).click();
        await editor.getByRole('button', { name: button, exact: true }).click();
        const over = button === 'Add Subtask'
            ? page.getByRole('dialog').filter({ has: page.locator('.editor-title', { hasText: /^New subtask of/ }) })
            : page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
        await expect(over).toBeVisible();
        if (typed && button === 'Add Subtask') {
            await over.getByRole('textbox', { name: 'Title', exact: true }).fill('Second step');
        }
        else if (typed) {
            await over.locator('.cm-content').click();
            await page.keyboard.insertText('Second step');
        }

        release();
        await expect.poll(() => repository.writes.length).toBe(1);
        // Past the closing transition the editor would have, had the save closed it.
        await page.waitForTimeout(1000);
        await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
        await over.getByRole('button', { name: 'Cancel', exact: true }).click();
        await expect(over).toBeHidden();
        await expect(field).toHaveValue('First step');
        await expect(editor.locator('.v-overlay__content > .v-progress-linear')).toHaveAttribute('aria-hidden', 'true');
        await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
        await expect(editor.getByRole('button', { name: 'Save & Close', exact: true })).toBeDisabled();
    });
}

// Nor is an editor opened again while a save that closes ran the one that asked to close: it is
// opened anew on the task, which the save is not to close on its reader.
test('leaves open the editor opened again while a save that closes ran', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    // Written at once, and listed only after a while, which the save waits for.
    let written = false;
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        written = true;
        await route.fallback();
    });
    await page.route(`${API_URL}v2/entries**`, async (route) => {
        if (written) {
            await new Promise((resolve) => setTimeout(resolve, 2000));
        }
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
    await expect.poll(() => repository.writes.length).toBe(1);
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    // Forward, as the list is covered while it is brought up to date.
    await page.goForward();
    await expect(title(page)).toHaveValue('First step');

    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(listed(page, 'First step')).toBeAttached();
    // Past the closing transition a close would start.
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('First step');
});

// Saved, but not read again, the editor has no note to count the next change from: it says so,
// and keeps the edit as unsaved rather than claim it matches a note it has not seen.
test('says so when a saved task cannot be read again', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let written = false;
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        written ||= route.request().method() === 'POST';
        await route.fallback();
    });
    await page.route(`${API_URL}v2/files/**`, (route) => written && route.request().method() === 'GET' ? route.fulfill({ status: 500, json: {} }) : route.fallback());
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();

    await expect(page.getByText('Saved "First step", but could not read it again')).toBeVisible();
    expect(repository.writes.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(title(page)).toHaveValue('First step');
    await expect(save).toBeEnabled();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(500);
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('First step');
});

// Under the task the editor holds, in a dialog of its own over the editor, which keeps what was
// typed into it. A draft has no task to add one under yet.
test('adds a subtask from the editor', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    await title(page).fill('Project, renamed');
    await dialog(page).getByRole('button', { name: 'Add Subtask' }).click();

    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Project"' });
    await expect(draft).toBeVisible();
    for (const name of ['Add Subtask', 'Quick Add', 'More']) {
        await expect(draft.getByRole('button', { name, exact: true })).toHaveCount(0);
    }
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Second step');
    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
    expect(repository.writes[0].content).toContain('# Second step\n');
    await expect(draft).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status', PROJECT));
    await expect(title(page)).toHaveValue('Project, renamed');
    await expect(listed(page, 'Second step')).toBeVisible();
});

// The saves' keys are the dialog's on top: the draft over the editor is created alone, and the
// change under it waits for the next press, once the draft has closed.
test('saves with Ctrl+Enter and Ctrl+S only the task in the dialog on top', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    await title(page).fill('Project, renamed');
    await dialog(page).getByRole('button', { name: 'Add Subtask' }).click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Project"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Second step');
    await page.keyboard.press('Control+Enter');
    await expect(draft).toBeHidden();
    expect(repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
    expect(repository.writes[0].content).toContain('# Second step\n');
    await expect(title(page)).toHaveValue('Project, renamed');

    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.writes[1].path).toBe(`.tasks/${PROJECT}.md`);
    expect(repository.writes[1].content).toContain('# Project, renamed\n');
});

// In the directory named by its UUID alone, where the task view looks for the tasks under it.
test('adds a subtask under a task named with a readable prefix', async ({ context, page }) => {
    const PLAN = uuid(4);
    const repository = await mockBackend(context, { ...NOTES, [`.tasks/plan-${PLAN}.md`]: note('Plan') });
    await page.goto(`/tasks-next/${PLAN}/descendants/status?task=${PLAN}`);
    await dialog(page).getByRole('button', { name: 'Add Subtask' }).click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Plan"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('First step');
    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PLAN}/[0-9a-f-]{36}\\.md$`))]);
    await expect(draft).toBeHidden();
    await expect(listed(page, 'First step')).toBeVisible();
});

// Back where it was in the editor, which Escape closes while the draft's snackbar still shows.
test('closes the editor with Escape after adding a subtask', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    const add = dialog(page).getByRole('button', { name: 'Add Subtask' });
    await add.click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Project"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Second step');
    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect(draft).toBeHidden();
    await expect(add).toBeFocused();

    const created = page.getByText('Task "Second step" created successfully!');
    await expect(created).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(created).toBeVisible();
    await expect(page).toHaveURL(url('_', 'status'));
});

// An outline of them, under the task the editor holds, as from the toolbar under the selected one.
test('quick adds subtasks from the editor', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    await title(page).fill('Project, renamed');
    await dialog(page).getByRole('button', { name: 'Quick Add' }).click();

    const outline = page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
    await expect(outline.getByRole('button', { name: 'Under: Project' })).toBeVisible();
    await outline.locator('.cm-content').click();
    await page.keyboard.insertText('Second step\nThird step');
    await outline.getByRole('button', { name: 'Add 2 tasks' }).click();
    const under = expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`));
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([under, under]);
    await expect(outline).toBeHidden();
    await expect(dialog(page).getByRole('button', { name: 'Quick Add' })).toBeFocused();
    await expect(page).toHaveURL(url('_', 'status', PROJECT));
    await expect(title(page)).toHaveValue('Project, renamed');
    await expect(listed(page, 'Third step')).toBeVisible();
});

// The toolbar's still goes under the selected task, whatever the editor's went under.
test('quick adds from the toolbar under the selected task after the editor', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    await dialog(page).getByRole('button', { name: 'Quick Add' }).click();
    const outline = page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
    await expect(outline.getByRole('button', { name: 'Under: Step' })).toBeVisible();
    await outline.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(outline).toBeHidden();
    await opened(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();

    await page.locator('.item-view .v-toolbar').getByTitle('Quick add', { exact: true }).click();
    await expect(outline.getByRole('button', { name: 'Under: Project' })).toBeVisible();
});

// What was typed is still there to save again.
test('keeps the editor open when a save fails', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let failing = true;
    await page.route(`${API_URL}v2/task-changes`, (route) => failing && route.request().method() === 'POST' ? route.fulfill({ status: 500, json: {} }) : route.fallback());
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(page.getByText('Could not save "First step"')).toBeVisible();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('First step');

    failing = false;
    await save.click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(save).toBeDisabled();
});

// The editor stays open after a save, and the note can move on while it is: completed through
// MCP, edited on another device. A save is made of the note as it stands where what it changes is
// as the editor read it: the change elsewhere stays, and the editor shows it.
test('saves over a change made since the task was opened to something else, and shows it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    const done = note('Step').replace('kind: todo', 'kind: done\n    completed_at: 2026-10-04 12:00:00+09:00');
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Done elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, done]);

    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => repository.writes.length).toBe(2);
    // Both changes, as the stand-in writes a task's frontmatter.
    expect(repository.writes[1].content).toMatch(/kind: done\n\s+completed_at: 2026-10-04 12:00:00\+09:00\n---\n\n# First step\n$/);
    expect(repository.taskChanges).toEqual([{ path: `.tasks/${PROJECT}/${STEP}.md`, change: { title: 'First step' } }]);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(dialog(page).getByRole('combobox', { name: 'Status' })).toHaveValue('Done');
    await expect(title(page)).toHaveValue('First step');
});

// But not where what it changes was changed too: that would undo a change nobody here has seen.
test('refuses to save over a change made since the task was opened to what it changes', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    const renamed = note('Step one');
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Renamed elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, renamed]);
    expect(repository.writes).toHaveLength(1);

    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByText('What this changes was changed elsewhere too since the task was opened.')).toBeVisible();
    expect(repository.writes).toHaveLength(1);
    expect(repository.writes[0].content).toBe(renamed);
    await expect(title(page)).toHaveValue('First step');
});

// A save whose answer was lost was made all the same, and the editor, still counting from the note
// it read, sends it again: the note already says all of it, so moried writes nothing and the save
// goes through, rather than being refused as made of a note changed since by its own first try.
test('saves again a change already made of the note it was read from', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    // The first try, which reached moried, of the version the editor read.
    const path = `.tasks/${PROJECT}/${STEP}.md`;
    const first = await page.evaluate(async ([url, path]) => {
        const files = await fetch(`${url}v2/files/${path}`);
        const response = await fetch(`${url}v2/task-changes`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ path, version: files.headers.get('etag'), change: { title: 'First step' } }),
        });
        return response.status;
    }, [API_URL, path]);
    expect(first).toBe(200);
    expect(repository.writes).toHaveLength(1);

    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => repository.taskChanges).toHaveLength(2);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(page.getByText('changed elsewhere')).toBeHidden();
    expect(repository.taskChanges[1]).toEqual({ path, change: { title: 'First step' } });
    expect(repository.writes).toHaveLength(1);
    await expect(title(page)).toHaveValue('First step');
});

// The editor saves to the path it read the task from, which a move, a rename or a deletion
// elsewhere empties: moried finds no note there. Said so, rather than as moried's bare 404, and the
// editor stays open on what was typed.
test('says a task moved elsewhere since it was opened was not saved', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    await page.evaluate(async ([url, path]) => {
        await fetch(url, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ path, parent: null }),
        });
    }, [`${API_URL}v2/task-moves`, `.tasks/${PROJECT}/${STEP}.md`]);
    expect(repository.renames).toEqual([{ from: `.tasks/${PROJECT}/${STEP}.md`, to: `.tasks/${STEP}.md` }]);

    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByText('The task was moved, renamed or deleted elsewhere since it was opened, so it was not saved.')).toBeVisible();
    expect(repository.taskChanges).toEqual([]);
    await expect(title(page)).toHaveValue('First step');
});

// Many older notes write a status's time without its offset, which every reader takes and no tool
// writes. moried keeps one the editor sends back unchanged, so the editor must not refuse it either:
// the task would be unsavable over a time nobody touched.
test('saves a done task whose time is written without its offset, keeping that time', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        ...NOTES,
        [`.tasks/${PROJECT}/${STEP}.md`]: note('Step').replace('kind: todo', 'kind: done\n    completed_at: 2024-03-01 10:00'),
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');
    // The focus the dialog moves to the title once it has opened would take what is typed.
    await opened(page);

    await dialog(page).getByRole('textbox', { name: 'Completion note (optional)' }).fill('Shipped');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => repository.taskChanges).toEqual([{
        path: `.tasks/${PROJECT}/${STEP}.md`,
        change: { status: { kind: 'done', completed_at: '2024-03-01 10:00', completion_note: 'Shipped' } },
    }]);
});

// The save is read back, and what the read finds can be a change that landed after it. The form,
// kept for what was typed meanwhile, still counts from the save, so the next is made of the note
// as it stands only where what it changes is as the save left it, as here, and the change kept.
test('saves over a change that landed while the last one was read back, keeping it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/files/**`, async (route) => {
        if (repository.writes.length > 0 && route.request().method() === 'GET') {
            await held;
        }
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(1);

    await title(page).fill('First step, revised');
    const dated = note('First step', ['  deadline: 2026-10-20']);
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Dated elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, dated]);
    expect(repository.writes).toHaveLength(2);
    release();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(title(page)).toHaveValue('First step, revised');

    await save.click();
    await expect.poll(() => repository.writes.length).toBe(3);
    expect(repository.writes[2].content).toMatch(/deadline: 2026-10-20\n---\n\n# First step, revised\n$/);
});

// A save is made of the note as it stands where what it changes is as the editor read it, so the
// note written can hold a change made elsewhere. The form, typed into while the save ran, keeps
// what was typed and takes that change, or the next save would send the form's old status back.
test('takes in a change elsewhere that a save brought, keeping what was typed meanwhile', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/files/**`, async (route) => {
        if (repository.taskChanges.length > 0 && route.request().method() === 'GET') {
            await held;
        }
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    const done = note('Step').replace('kind: todo', 'kind: done\n    completed_at: 2026-10-04 12:00:00+09:00');
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Done elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, done]);

    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(2);
    await title(page).fill('First step, revised');
    release();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(title(page)).toHaveValue('First step, revised');
    await expect(dialog(page).getByRole('combobox', { name: 'Status' })).toHaveValue('Done');

    await save.click();
    await expect.poll(() => repository.writes.length).toBe(3);
    expect(repository.taskChanges[1]).toEqual({ path: `.tasks/${PROJECT}/${STEP}.md`, change: { title: 'First step, revised' } });
    expect(repository.writes[2].content).toMatch(/kind: done\n[\s\S]*# First step, revised\n$/);
});

// What was typed while a save ran was made of what the form showed, not of the note the save
// wrote: where that note holds a change made elsewhere to the same field, the next save is
// refused, as it would have been typed before the save, rather than made over that change.
test('refuses a save of what was typed while the last one ran over a change elsewhere to it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/files/**`, async (route) => {
        if (repository.taskChanges.length > 0 && route.request().method() === 'GET') {
            await held;
        }
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    const estimated = note('Step', ['  estimate: 2h']);
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Estimated elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, estimated]);

    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(2);
    await dialog(page).getByRole('textbox', { name: 'Estimate', exact: true }).fill('3h');
    release();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await save.click();
    await expect(page.getByText('What this changes was changed elsewhere too since the task was opened.')).toBeVisible();
    expect(repository.writes).toHaveLength(2);
    expect(repository.writes[1].content).toMatch(/estimate: 2h\n[\s\S]*# First step\n$/);
});

// The save went through and wrote a change made elsewhere, which the form takes in though the
// note could not be read back: the next save would otherwise send the status it still showed.
test('takes in a change elsewhere that a save brought, though it could not read the save back', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/files/**`, (route) => repository.taskChanges.length > 0 && route.request().method() === 'GET' ? route.fulfill({ status: 500, json: {} }) : route.fallback());
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    const done = note('Step').replace('kind: todo', 'kind: done\n    completed_at: 2026-10-04 12:00:00+09:00');
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Done elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${PROJECT}/${STEP}.md`, done]);

    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(page.getByText('Saved "First step", but could not read it again')).toBeVisible();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(dialog(page).getByRole('combobox', { name: 'Status' })).toHaveValue('Done');

    await title(page).fill('First step, again');
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(3);
    expect(repository.taskChanges[1]).toEqual({ path: `.tasks/${PROJECT}/${STEP}.md`, change: { title: 'First step, again' } });
    expect(repository.writes[2].content).toMatch(/kind: done\n[\s\S]*# First step, again\n$/);
});

// The save went through: the next one counts from it, though the note could not be read back.
test('saves again after a save it could not read back', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let written = false;
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        written ||= route.request().method() === 'POST';
        await route.fallback();
    });
    await page.route(`${API_URL}v2/files/**`, (route) => written && route.request().method() === 'GET' ? route.fulfill({ status: 500, json: {} }) : route.fallback());
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(page.getByText('Saved "First step", but could not read it again')).toBeVisible();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await title(page).fill('First step, again');
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.writes[1].content).toContain('# First step, again\n');
});

// moried edits the note in place, from what the save names, so the next save names what differs
// from the note the last one wrote, not from the one opened: a field set back as it was opened is
// a change of the note that save left.
test('saves a field set back as it was opened after a save it could not read back', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let written = false;
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        written ||= route.request().method() === 'POST';
        await route.fallback();
    });
    await page.route(`${API_URL}v2/files/**`, (route) => written && route.request().method() === 'GET' ? route.fulfill({ status: 500, json: {} }) : route.fallback());
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(page.getByText('Saved "First step", but could not read it again')).toBeVisible();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await title(page).fill('Step');
    await dialog(page).locator('.cm-content').click();
    await page.keyboard.type('Ask for the figures.');
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(2);
    expect(repository.writes[1].content).toContain('# Step\n');
    expect(repository.writes[1].content).toContain('Ask for the figures.');
});

// Opened by its address, the dialog has no button of its own for Vuetify to give focus back to.
test('gives focus back to the task it was opened from once closed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').focus();
    await page.keyboard.press('Enter');
    await expect(title(page)).toHaveValue('Step');

    await opened(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(listed(page, 'Step')).toBeFocused();
});

// Moved out of sight, as into a task whose branch is closed, it would be lost from the tree.
test('opens the tree down to a task moved from its editor', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await expect(row(page, 'Step')).toHaveCount(0);
    await listed(page, 'Errand').click();
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const picker = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await picker.getByRole('treeitem', { name: 'Project' }).click();
    await picker.getByRole('button', { name: 'Move Here' }).click();
    await expect(page).toHaveURL(url('_', 'status', ERRAND));

    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(row(page, 'Errand')).toBeVisible();
    await expect(row(page, 'Step')).toBeVisible();
});

// Back changes the address, which would close the editor and throw away what was typed, where
// Escape and a click outside cannot.
test('keeps an unsaved edit open on Back', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    await listed(page, 'Step').click();
    await title(page).fill('First step');

    await page.evaluate(() => history.back());
    // Past the closing transition, which would keep the field in the page for a moment.
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url('_', 'status', STEP));
    await expect(title(page)).toHaveValue('First step');

    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
});

test('keeps an unsaved edit open on Back to another view', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/');
    await page.locator('.tasks-section .task-item', { hasText: 'Errand' }).click();
    await title(page).fill('Errand run');

    await page.evaluate(() => history.back());
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url(ERRAND, 'plan', ERRAND));
    await expect(title(page)).toHaveValue('Errand run');
});

// Vuetify keeps a new task's draft from Back by itself, but not from a Back to an entry a replace
// made: here, the one a closing editor left in place of its own, leading back to Home.
test('keeps an unsaved new task open on Back to another view', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/');
    await page.locator('.tasks-section .task-item', { hasText: 'Errand' }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await page.locator('.item-view .v-toolbar').getByRole('button', { name: 'Add', exact: true }).click();
    await title(page).fill('Draft');

    await page.evaluate(() => history.back());
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url(ERRAND, 'plan'));
    await expect(title(page)).toHaveValue('Draft');
});

// A link from another view opens the task in its own list. Closing it then stays in the task view
// rather than going back through history, which would leave it.
test('opens a task from another view, and closes it in place', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/');
    await page.locator('.tasks-section .task-item', { hasText: 'Errand' }).click();
    await expect(page).toHaveURL(url(ERRAND, 'plan', ERRAND));
    await expect(title(page)).toHaveValue('Errand');

    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(ERRAND, 'plan'));
    await expect(page.locator('.app-bar-current')).toHaveText('Errand');

    await page.goBack();
    await expect(page).toHaveURL(/\/$/);
});

// The task whose descendants are listed, edited over that list.
test('edits the selected task from the toolbar, and closes back to its list', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/schedule`);
    const edit = page.locator('.item-view .v-toolbar').getByRole('link', { name: 'Edit', exact: true });
    // Its address is the list's own but for the query, which Vuetify ignores in marking a link
    // current unless told otherwise.
    await expect(edit).not.toHaveAttribute('aria-current', 'page');
    await edit.click();
    await expect(page).toHaveURL(url(PROJECT, 'schedule', PROJECT));
    await expect(title(page)).toHaveValue('Project');
    // Nor drawn as current under the editor, which would show as the editor fades.
    await expect(edit).not.toHaveClass(/v-btn--active/);

    await opened(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'schedule'));
});

// All tasks is no task, and neither is an id the listing does not hold, such as a tag group's in
// the address the tree gave the group: that lists every task, as All tasks does.
for (const selection of ['_', 'tag-group-Untagged']) {
    test(`has no task to edit from the toolbar with ${selection} selected`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto(`/tasks-next/${selection}/descendants/status`);
        await expect(listed(page, 'Errand')).toBeVisible();
        await expect(listed(page, 'Step')).toBeVisible();
        await expect(page.locator('.app-bar-current')).toHaveText('All tasks');
        await expect(page.locator('.item-view .v-toolbar').getByRole('button', { name: 'Edit', exact: true })).toBeDisabled();
    });
}

// A row's own button edits its task where the list is, as its "+" adds one under it there.
test('edits a task from its row in the tree, over the list as it is', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const project = row(page, 'Project');
    await project.hover();
    await project.getByRole('button', { name: 'Edit task', exact: true }).click();
    await expect(page).toHaveURL(url('_', 'status', PROJECT));
    await expect(title(page)).toHaveValue('Project');
    await expect(page.locator('.app-bar-current')).toHaveText('All tasks');

    await opened(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
});

// The button is hidden once the pointer has left its row, and a hidden button takes no focus.
test('gives focus back to the row a task was edited from', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const project = row(page, 'Project');
    await project.hover();
    await project.getByRole('button', { name: 'Edit task', exact: true }).click();
    await opened(page);
    await page.mouse.move(0, 0);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(project).toBeFocused();
});

// The editor was a tab beside the list, and its addresses are in bookmarks and history.
test('opens a task from the address of its former editor tab', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${STEP}/selected/schedule`);
    await expect(page).toHaveURL(url(STEP, 'schedule', STEP));
    await expect(title(page)).toHaveValue('Step');
});

test('deletes a task opened from a list, and goes back to the list', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));
    await expect(listed(page, 'Step')).toHaveCount(0);
});

// A save writes to the path it started with, which a move meanwhile would leave behind, and the
// editor then reads the note again from that path.
test('moves no task while its save runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-changes`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    let reading!: () => void;
    const reread = new Promise<void>((resolve) => {
        reading = resolve;
    });
    await page.route(`${API_URL}v2/files/**`, async (route) => {
        if (repository.writes.length > 0 && route.request().method() === 'GET') {
            reading();
            await new Promise((resolve) => setTimeout(resolve, 1000));
        }
        await route.fallback();
    });
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    const changeParent = dialog(page).getByRole('button', { name: 'Change Parent' });
    await expect(changeParent).toBeDisabled();
    await changeParent.click({ force: true });

    await reread;
    await expect(changeParent).toBeDisabled();
    await changeParent.click({ force: true });
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) })).toHaveCount(0);
    await expect(changeParent).toBeEnabled();
});

// A save writes to the path the task is at, and one during a move would write the moved task
// back where it was. The move ends once the editor has read the task from where it went.
test('saves no task while it moves', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    let moving!: () => void;
    const renamed = new Promise<void>((resolve) => {
        moving = resolve;
    });
    await page.route(`${API_URL}v2/task-moves`, async (route) => {
        moving();
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    let reading!: () => void;
    const reread = new Promise<void>((resolve) => {
        reading = resolve;
    });
    await page.route(`${API_URL}v2/files/.tasks/${PROJECT}/${ERRAND}.md`, async (route) => {
        reading();
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await route.fallback();
    });
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    await title(page).fill('Errand, revised');
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const picker = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await picker.getByRole('treeitem', { name: 'Project' }).click();
    await picker.getByRole('button', { name: 'Move Here' }).click();

    const save = dialog(page).getByRole('button', { name: /^(Save|Create)$/ });
    await renamed;
    await expect(save).toBeDisabled();
    await save.click({ force: true });
    // Moved, and read again from where it went, the form counted against no task meanwhile.
    await reread;
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(save).toBeDisabled();
    await save.click({ force: true });

    await expect(save).toHaveText('Save');
    await expect(title(page)).toHaveValue('Errand, revised');
    expect(repository.writes).toEqual([]);
    await save.click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([`.tasks/${PROJECT}/${ERRAND}.md`]);
    expect(repository.writes[0].content).toContain('deadline: 2026-10-04');
});

// A deletion names the version of the note the editor counts from, which a save meanwhile moves
// on, and the path the task is at, which a move meanwhile leaves: it would be refused as of a task
// changed, or moved, elsewhere.
for (const [action, held] of [['save', 'v2/task-changes'], ['move', 'v2/task-moves']] as const) {
    test(`deletes no task while its ${action} runs`, async ({ context, page }) => {
        const repository = await mockBackend(context, NOTES);
        await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
        const release = await hold(page, held);
        await expect(title(page)).toHaveValue('Errand');
        if (action === 'save') {
            await title(page).fill('Errand, revised');
            await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
        }
        else {
            await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
            const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
            await mover.getByRole('treeitem', { name: 'Project' }).click();
            await mover.getByRole('button', { name: 'Move Here' }).click();
        }
        const remove = dialog(page).getByRole('button', { name: 'Delete', exact: true });
        await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
        await expect(remove).toBeDisabled();
        await remove.click({ force: true });

        release();
        await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
        await expect(remove).toBeEnabled();
        expect(repository.deletes).toEqual([]);
        await expect(page.getByText('Could not delete')).toHaveCount(0);
    });
}

test('keeps the editor open when a delete fails', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/task-deletions`, (route) => route.fulfill({ status: 500, json: {} }));
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByText('Could not delete "Step"')).toBeVisible();
    await expect(page).toHaveURL(url(PROJECT, 'status', STEP));
    await expect(title(page)).toHaveValue('Step');
});

// Deleting its file would leave Step at the top of the tree, with nothing to say what it was part of.
test('deletes no task that has subtasks', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    await expect(title(page)).toHaveValue('Project');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByText('Could not delete "Project": It has subtasks.')).toBeVisible();
    expect(repository.deletes).toEqual([]);
    await expect(title(page)).toHaveValue('Project');
});

// The editor deletes the task it shows. One completed through MCP, or edited on another device,
// since it was opened holds a change its reader has not seen, and moried leaves it.
test('deletes no task that has changed since it was opened', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    await expect(title(page)).toHaveValue('Errand');
    await page.evaluate(async ([url, content]) => {
        await fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Edited elsewhere' } }),
        });
    }, [`${API_URL}notes/.tasks/${ERRAND}.md`, note('Errand, with more to it')]);
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    // Named as the listing has it by then, which may have caught up with the change.
    await expect(page.getByText(/Could not delete "Errand.*": The task changed elsewhere since it was opened\./)).toBeVisible();
    expect(repository.deletes).toEqual([]);
    await expect(title(page)).toHaveValue('Errand');
});

// Its list was of what lay under it, which went with it.
test('deletes the selected task, and lists every task', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${ERRAND}/descendants/status?task=${ERRAND}`);
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ERRAND}.md`]);
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
    await expect(listed(page, 'Project')).toBeVisible();
    await expect(listed(page, 'Errand')).toHaveCount(0);
});

// A deletion takes a moment, and holds back what would write the task meanwhile: a save, a move or a
// second press, each of which moried would refuse as of a task gone elsewhere.
test('deletes a task once however often Delete is pressed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    const release = await hold(page, 'v2/task-deletions');
    await expect(title(page)).toHaveValue('Errand');
    await title(page).fill('Errand, revised');
    const remove = dialog(page).getByRole('button', { name: 'Delete', exact: true });
    await remove.dblclick();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    for (const name of ['Delete', 'Change Parent', 'Save', 'Save & Close']) {
        await expect(dialog(page).getByRole('button', { name, exact: true })).toBeDisabled();
    }
    await page.keyboard.press('Control+s');
    await remove.click({ force: true });

    release();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ERRAND}.md`]);
    await expect(dialog(page)).toBeHidden();
    await page.waitForTimeout(500);
    expect(repository.taskChanges).toEqual([]);
    await expect(page.getByText('Could not')).toHaveCount(0);
});

// A subtask, or an outline of them, started under a task being deleted would have nothing to be
// made under once it is gone.
test('starts nothing under a task while it is deleted', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    const release = await hold(page, 'v2/task-deletions');
    await expect(title(page)).toHaveValue('Errand');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    for (const name of ['Add Subtask', 'Quick Add']) {
        const button = dialog(page).getByRole('button', { name, exact: true });
        await expect(button).toBeDisabled();
        await button.click({ force: true });
    }
    // As long as one would take to open.
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);

    release();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ERRAND}.md`]);
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url('_', 'status'));
    await expect(page.getByRole('dialog')).toHaveCount(0);
});

// A subtask, or an outline of them, is made under the path the listing has its parent at, which a
// move under way is leaving: made once moried has moved the parent, and before the listing shows it,
// it would be refused as under a task that is not there. So neither is started until the move ends,
// and one started then goes where the move put the task.
test('starts nothing under a task while it is moved', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${ERRAND}`);
    const release = await hold(page, 'v2/task-moves');
    await expect(title(page)).toHaveValue('Errand');
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Project' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await expect(mover).toBeHidden();
    for (const name of ['Add Subtask', 'Quick Add']) {
        const button = dialog(page).getByRole('button', { name, exact: true });
        await expect(button).toBeDisabled();
        await button.click({ force: true });
    }
    // As long as one would take to open.
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);

    release();
    await expect.poll(() => repository.moves.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    const add = dialog(page).getByRole('button', { name: 'Add Subtask', exact: true });
    await add.click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Errand"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Errand, first part');
    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.taskCreations.map((made) => made[0].path))
        .toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/${ERRAND}/[0-9a-f-]{36}\\.md$`))]);
    await expect(draft).toBeHidden();
});

// A deletion takes a moment, and the editor opened on another task while it runs is not the one it
// was asked from: that one stays open once the task is gone, with what was typed into it.
test('leaves open the editor of another task opened while a deletion ran', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    const release = await hold(page, 'v2/task-deletions');
    await listed(page, 'Errand').click();
    await expect(title(page)).toHaveValue('Errand');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');
    await title(page).fill('Step, typed');

    release();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ERRAND}.md`]);
    await expect(listed(page, 'Errand')).toHaveCount(0);
    // Past the closing transition a close would start.
    await page.waitForTimeout(1000);
    await expect(page).toHaveURL(url('_', 'status', STEP));
    await expect(title(page)).toHaveValue('Step, typed');
});

// The task selected goes with its list, as when it is deleted from its own editor, and the editor
// open over that list on another task stays.
test('leaves open the editor of another task opened while the selected task was deleted', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${ERRAND}/descendants/status?task=${ERRAND}`);
    const release = await hold(page, 'v2/task-deletions');
    await expect(title(page)).toHaveValue('Errand');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    const project = row(page, 'Project');
    await project.hover();
    await project.getByRole('button', { name: 'Edit task', exact: true }).click();
    await expect(page).toHaveURL(url(ERRAND, 'status', PROJECT));
    await expect(title(page)).toHaveValue('Project');
    await title(page).fill('Project, typed');

    release();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${ERRAND}.md`]);
    await expect(page).toHaveURL(url('_', 'status', PROJECT));
    // Past the closing transition a close would start.
    await page.waitForTimeout(1000);
    await expect(title(page)).toHaveValue('Project, typed');
});

// Refused, the deletion names the task it was of, not the one open since.
test('names the task a deletion was of when it fails under another editor', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/tasks-next/_/descendants/status');
    let release = () => {};
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/task-deletions`, async (route) => {
        await released;
        await route.fulfill({ status: 500, json: {} });
    });
    await listed(page, 'Errand').click();
    await expect(title(page)).toHaveValue('Errand');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await listed(page, 'Step').click();
    await expect(title(page)).toHaveValue('Step');

    release();
    await expect(page.getByText('Could not delete "Errand"')).toBeVisible();
    await expect(title(page)).toHaveValue('Step');
});

// Beside the rest, they would wrap the header onto a second row at a phone's width, where the two
// saves are kept in sight.
test('keeps adding subtasks and Delete in a menu on a phone', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/_/descendants/status?task=${PROJECT}`);
    await expect(title(page)).toHaveValue('Project');
    const heading = dialog(page).locator('.editor-heading');
    // On one row when every button reaches below where every other starts.
    const boxes = await heading.locator('.v-btn').evaluateAll((buttons) => buttons.map((button) => {
        const { top, bottom } = button.getBoundingClientRect();
        return { top, bottom };
    }));
    expect(boxes).toHaveLength(6);
    expect(Math.max(...boxes.map(({ top }) => top))).toBeLessThan(Math.min(...boxes.map(({ bottom }) => bottom)));
    await expect(dialog(page).getByRole('button', { name: 'Add Subtask' })).toHaveCount(0);
    await expect(dialog(page).getByRole('button', { name: 'Delete' })).toHaveCount(0);
    await expect(dialog(page).getByRole('button', { name: 'Save', exact: true })).toBeVisible();
    await expect(dialog(page).getByRole('button', { name: 'Save & Close', exact: true })).toBeVisible();

    await dialog(page).getByRole('button', { name: 'More', exact: true }).click();
    await expect(page.locator('.v-menu .v-list-item').filter({ hasText: 'Delete' })).toBeVisible();
    await page.locator('.v-menu .v-list-item').filter({ hasText: 'Quick Add' }).click();
    const outline = page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
    await expect(outline.getByRole('button', { name: 'Under: Project' })).toBeVisible();
    await outline.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(outline).toBeHidden();

    await dialog(page).getByRole('button', { name: 'More', exact: true }).click();
    await page.locator('.v-menu .v-list-item').filter({ hasText: 'Add Subtask' }).click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Project"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Second step');
    await draft.getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
});

test('deletes a task from the menu on a phone', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    await expect(title(page)).toHaveValue('Step');
    await dialog(page).getByRole('button', { name: 'More', exact: true }).click();
    await page.locator('.v-menu .v-list-item').filter({ hasText: 'Delete' }).click();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    await expect(dialog(page)).toBeHidden();
});

// As the button beside the saves is on a wider screen.
test('deletes no task from the menu on a phone while its save runs', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    const release = await hold(page, 'v2/task-changes');
    await expect(title(page)).toHaveValue('Step');
    await title(page).fill('First step');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await dialog(page).getByRole('button', { name: 'More', exact: true }).click();
    const remove = page.locator('.v-menu .v-list-item').filter({ hasText: 'Delete' });
    await expect(remove).toHaveClass(/v-list-item--disabled/);
    await remove.dispatchEvent('click');

    release();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(remove).not.toHaveClass(/v-list-item--disabled/);
    expect(repository.deletes).toEqual([]);
    await expect(page.getByText('Could not delete')).toHaveCount(0);
});

// As the buttons are on a wider screen.
test('starts nothing under a task from the menu on a phone while it is deleted', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    const repository = await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status?task=${STEP}`);
    const release = await hold(page, 'v2/task-deletions');
    await expect(title(page)).toHaveValue('Step');
    const more = dialog(page).getByRole('button', { name: 'More', exact: true });
    await more.click();
    await page.locator('.v-menu .v-list-item').filter({ hasText: 'Delete' }).click();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await more.click();
    for (const name of ['Add Subtask', 'Quick Add', 'Delete']) {
        const item = page.locator('.v-menu .v-list-item').filter({ hasText: name });
        await expect(item).toHaveClass(/v-list-item--disabled/);
        await item.dispatchEvent('click');
    }
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);

    release();
    await expect.poll(() => repository.deletes).toEqual([`.tasks/${PROJECT}/${STEP}.md`]);
    await expect(dialog(page)).toBeHidden();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(page.getByText('Could not delete')).toHaveCount(0);
});

// Full screen, with no scrim to click or Escape to press, so Cancel is the way out.
test('closes the editor full screen on a phone with Cancel', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    await mockBackend(context, NOTES);
    await page.goto(`/tasks-next/${PROJECT}/descendants/status`);
    await listed(page, 'Step').click();
    await expect(page.locator('.v-dialog--fullscreen').filter({ has: page.locator('.task-editor-next') })).toBeVisible();

    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(url(PROJECT, 'status'));
});
