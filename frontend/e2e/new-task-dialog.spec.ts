import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

const PROJECT = uuid(1);

const NOTES = {
    'projects/plan.md': '# Plan\n',
    [`.tasks/${PROJECT}.md`]: '---\ntask:\n    status: {kind: todo}\n---\n\n# Project\n',
};

const TASK = /^\.tasks\/[0-9a-f-]{36}\.md$/;

// The editor's dialog, told apart from the parent picker that opens over it.
function dialog(page: Page): Locator {
    return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
}

function picker(page: Page): Locator {
    return page.getByRole('dialog').filter({ hasText: 'Select a parent for the new task' });
}

async function chooseParent(page: Page, choose: (picker: Locator) => Promise<void>) {
    await dialog(page).getByRole('button', { name: 'Choose Parent' }).click();
    await choose(picker(page));
    await picker(page).getByRole('button', { name: 'Choose', exact: true }).click();
    await expect(picker(page)).toBeHidden();
}

function title(page: Page): Locator {
    return dialog(page).getByRole('textbox', { name: 'Title', exact: true });
}

// The bar the dialog shows while a save runs, until the editor has read the saved note again, which
// holds back the next save and Change Parent.
function saving(page: Page): Locator {
    return dialog(page).locator('.v-overlay__content > .v-progress-linear');
}

async function openNewTask(page: Page) {
    await page.getByRole('listitem').filter({ hasText: /^Add$/ }).first().click();
    await page.locator('.v-menu').getByText('New task', { exact: true }).click();
    await expect(title(page)).toBeVisible();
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

// Makes the task titled `name` from a dialog opened on the drawer, which stays open on it.
async function createTask(page: Page, name: string) {
    await openNewTask(page);
    await title(page).fill(name);
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
}

// Whether a snackbar says a task was made, as the page stands. Asked once rather than waited out
// with `toBeHidden`, which retries for five seconds: the snackbar goes by itself after as long, so
// that would pass on one that had been shown.
async function saysCreated(page: Page): Promise<boolean> {
    return page.locator('.v-snackbar').filter({ hasText: 'created' }).isVisible();
}

// Over a note, whose view takes `e` to open its editor: the title is typed key by key, as a
// person types it, so the note would take every `e` if it still listened.
test('creates a task from the drawer without leaving the view', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await openNewTask(page);
    await title(page).pressSequentially('Write the review');
    await expect(title(page)).toHaveValue('Write the review');

    await dialog(page).getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.writes.filter((write) => TASK.test(write.path)).length).toBe(1);
    const created = repository.writes.find((write) => TASK.test(write.path))!;
    expect(created.content).toContain('Write the review');
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(/\/note\/projects\/plan\.md$/);

    const snackbar = page.locator('.v-snackbar', { hasText: 'Task "Write the review" created successfully!' });
    await expect(snackbar).toBeVisible();
    await snackbar.getByRole('button', { name: 'Open' }).click();
    const uuid = created.path.slice('.tasks/'.length, -'.md'.length);
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${uuid}/descendants/plan\\?task=${uuid}$`));
});

// Made, it is the task's own editor, as in the task view: what is filled in after changes the task
// made, and closing says it was made, with the way to it.
test('stays open on the task it creates, to fill it in', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await openNewTask(page);
    await title(page).fill('Write the review');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    const [{ path }] = repository.taskCreations[0];
    expect(path).toMatch(TASK);
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
    await expect(save).toBeDisabled();
    expect(await saysCreated(page)).toBe(false);

    await dialog(page).locator('.cm-content').click();
    await page.keyboard.type('Ask for the figures.');
    await save.click();
    await expect.poll(() => repository.taskChanges).toEqual([{ path, change: { body: 'Ask for the figures.' } }]);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(save).toBeDisabled();
    await expect(dialog(page)).toBeVisible();

    await title(page).fill('Write the annual review');
    await page.keyboard.press('Control+Enter');
    await expect.poll(() => repository.taskChanges.length).toBe(2);
    expect(repository.taskChanges[1]).toEqual({ path, change: { title: 'Write the annual review' } });
    expect(repository.taskCreations).toHaveLength(1);
    await expect(dialog(page)).toBeHidden();
    await expect(page).toHaveURL(/\/note\/projects\/plan\.md$/);
    await expect(page.locator('.v-snackbar', { hasText: 'Task "Write the annual review" created successfully!' })).toBeVisible();
});

// Cancel after Create would read as taking the task made back, which it does not: the dialog closes
// on the task made, which is said to be made. So it says Close, until something is typed again.
test('says Close rather than Cancel once the task is made, until something is typed again', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    const actions = dialog(page).locator('.editor-actions');
    const cancel = actions.getByRole('button', { name: 'Cancel', exact: true });
    const close = actions.getByRole('button', { name: 'Close', exact: true });
    await expect(cancel).toHaveText('Cancel');
    await title(page).fill('Write the review');
    await expect(cancel).toBeVisible();

    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(close).toHaveText('Close');
    await expect(cancel).toHaveCount(0);

    await title(page).fill('Write the annual review');
    await expect(cancel).toBeVisible();
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => repository.taskChanges.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(close).toBeVisible();

    await close.click();
    await expect(dialog(page)).toBeHidden();
    await expect(page.locator('.v-snackbar', { hasText: 'Task "Write the annual review" created successfully!' })).toBeVisible();
    // The next draft has made nothing yet.
    await openNewTask(page);
    await expect(cancel).toBeVisible();
});

// The note read after Create is the one made, not another task to fill the form from afresh: what was
// typed while Create ran stays in the form, unsaved, for the next save.
test('keeps what is typed while Create runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await hold(page, 'v2/tasks');
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Write the review');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await dialog(page).locator('.cm-content').click();
    await page.keyboard.type('Ask for the figures.');
    release();
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(dialog(page).locator('.cm-content')).toHaveText('Ask for the figures.');

    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    const [{ path }] = repository.taskCreations[0];
    await expect.poll(() => repository.taskChanges).toEqual([{ path, change: { body: 'Ask for the figures.' } }]);
});

// As from the task view's editor: moved with what is typed into it kept, and saved where it went.
test('moves the task it creates', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Subtask');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    const [{ path }] = repository.taskCreations[0];
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await title(page).fill('Subtask, typed');

    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Project' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    const moved = `.tasks/${PROJECT}/${path.slice('.tasks/'.length)}`;
    await expect.poll(() => repository.moves).toEqual([[{ from: path, to: moved }]]);
    await expect(title(page)).toHaveValue('Subtask, typed');

    await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
    await expect.poll(() => repository.taskChanges).toEqual([{ path: moved, change: { title: 'Subtask, typed' } }]);
    await expect(dialog(page)).toBeHidden();
});

// Made where the listing could not be refreshed after it, the task is not in the listing the dialog
// names it from: it is named as it was saved, in the parent picker and in what goes wrong, rather
// than as a task with no title.
test('names the task it creates while the listing does not hold it', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Write the review');
    await page.route(`${API_URL}v2/entries**`, (route) => route.abort());
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page.locator('.v-snackbar').filter({ hasText: 'Created "Write the review", but the task list could not be refreshed' })).toBeVisible();
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await expect(mover).toContainText('Select a new parent for Write the review:');
    await mover.getByRole('treeitem', { name: 'Project' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await expect(page.locator('.v-snackbar').filter({ hasText: 'Could not move "Write the review"' })).toBeVisible();
});

// In a dialog of its own over this one, which stays as it was, as over the task view's editor.
test('adds a subtask to the task it creates', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Plan the trip');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    const parent = repository.taskCreations[0][0].path.slice('.tasks/'.length, -'.md'.length);
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await title(page).fill('Plan the summer trip');

    const add = dialog(page).getByRole('button', { name: 'Add Subtask' });
    await add.click();
    const draft = page.getByRole('dialog').filter({ hasText: 'New subtask of "Plan the trip"' });
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Book the hotel');
    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(2);
    expect(repository.taskCreations[1][0].path).toMatch(new RegExp(`^\\.tasks/${parent}/[0-9a-f-]{36}\\.md$`));
    await expect(draft).toBeHidden();
    await expect(add).toBeFocused();
    await expect(title(page)).toHaveValue('Plan the summer trip');
});

// Opened while Save & Close runs, a dialog over it is the next step taken from the task, so the
// editor stays open under it rather than close and take it away, as it stays open on what was typed
// into it meanwhile.
test('stays open under a subtask dialog opened while Save & Close runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Plan the trip');
    const parent = repository.taskCreations[0][0].path.slice('.tasks/'.length, -'.md'.length);
    const release = await hold(page, 'v2/task-changes');
    await title(page).fill('Plan the summer trip');
    // Told apart by their headings, as both are task editors.
    const editor = page.getByRole('dialog').filter({ has: page.locator('.editor-title', { hasText: /^Edit task$/ }) });
    const draft = page.getByRole('dialog').filter({ has: page.locator('.editor-title', { hasText: /^New subtask of/ }) });
    await editor.getByRole('button', { name: 'Save & Close', exact: true }).click();
    const add = editor.getByRole('button', { name: 'Add Subtask' });
    await add.click();
    await draft.getByRole('textbox', { name: 'Title', exact: true }).fill('Book the hotel');
    release();
    await expect.poll(() => repository.taskChanges.length).toBe(1);
    // Past the closing transition the editor would have, had the save closed it.
    await page.waitForTimeout(1000);
    await expect(draft.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Book the hotel');

    await draft.getByRole('button', { name: 'Create & Close', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(2);
    expect(repository.taskCreations[1][0].path).toMatch(new RegExp(`^\\.tasks/${parent}/[0-9a-f-]{36}\\.md$`));
    await expect(draft).toBeHidden();
    await expect(add).toBeFocused();
    await expect(editor.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Plan the summer trip');
    await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
});

// Left empty, too, as the task view's editor stays open under one, and the editor ends as after Save.
test('stays open under a Quick add dialog opened while Save & Close runs, left empty', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Plan the trip');
    const release = await hold(page, 'v2/task-changes');
    await title(page).fill('Plan the summer trip');
    await dialog(page).getByRole('button', { name: 'Save & Close', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Quick Add' }).click();
    const outline = page.getByRole('dialog').filter({ hasText: 'Quick add tasks' });
    await expect(outline).toBeVisible();
    release();
    await expect.poll(() => repository.taskChanges.length).toBe(1);
    // Past the closing transition the editor would have, had the save closed it.
    await page.waitForTimeout(1000);
    await outline.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(outline).toBeHidden();
    await expect(title(page)).toHaveValue('Plan the summer trip');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(dialog(page).getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    expect(await saysCreated(page)).toBe(false);
});

// Gone, so nothing is said to have been made.
test('deletes the task it creates', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Mistake');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    const [{ path }] = repository.taskCreations[0];
    await expect(dialog(page).locator('.editor-title')).toHaveText('Edit task');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');

    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => repository.deletes).toEqual([path]);
    await expect(dialog(page)).toBeHidden();
    await page.waitForTimeout(500);
    expect(await saysCreated(page)).toBe(false);
});

// As in the task view's editor: a deletion names the version the editor counts from, which the save
// moves on, and would be refused as of a task changed elsewhere.
test('deletes no task it creates while a save of it runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Plan the trip');
    const release = await hold(page, 'v2/task-changes');
    await title(page).fill('Plan the summer trip');
    await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
    const remove = dialog(page).getByRole('button', { name: 'Delete', exact: true });
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    await expect(remove).toBeDisabled();
    await remove.click({ force: true });

    release();
    await expect.poll(() => repository.taskChanges.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await expect(remove).toBeEnabled();
    expect(repository.deletes).toEqual([]);
    await expect(page.getByText('Could not delete')).toHaveCount(0);
    await expect(dialog(page)).toBeVisible();
});

// A deletion takes a moment, and holds back what would write the task meanwhile, as in the task
// view's editor: a save, a move or a second press, which moried would refuse as of a task gone.
test('deletes the task it creates once however often Delete is pressed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Mistake');
    const [{ path }] = repository.taskCreations[0];
    const release = await hold(page, 'v2/task-deletions');
    await title(page).fill('Mistake, revised');
    const remove = dialog(page).getByRole('button', { name: 'Delete', exact: true });
    await remove.dblclick();
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'false');
    for (const name of ['Delete', 'Change Parent', 'Save', 'Save & Close']) {
        await expect(dialog(page).getByRole('button', { name, exact: true })).toBeDisabled();
    }
    await page.keyboard.press('Control+s');
    await remove.click({ force: true });

    release();
    await expect.poll(() => repository.deletes).toEqual([path]);
    await expect(dialog(page)).toBeHidden();
    await page.waitForTimeout(500);
    expect(repository.taskChanges).toEqual([]);
    await expect(page.getByText('Could not')).toHaveCount(0);
    expect(await saysCreated(page)).toBe(false);
});

// As in the task view's editor: a subtask, or an outline of them, would be made under the path the
// task made is leaving.
test('opens nothing over the task it creates while that is moved', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Subtask');
    const release = await hold(page, 'v2/task-moves');
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Project' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await expect(mover).toBeHidden();
    for (const name of ['Add Subtask', 'Quick Add']) {
        const button = dialog(page).getByRole('button', { name });
        await expect(button).toBeDisabled();
        await button.click({ force: true });
    }
    // As long as one would take to open.
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);

    release();
    await expect.poll(() => repository.moves.length).toBe(1);
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    for (const name of ['Add Subtask', 'Quick Add']) {
        await expect(dialog(page).getByRole('button', { name })).toBeEnabled();
    }
});

// The dialog closes on the task once it is gone, and would take a dialog over it away with it, to
// open again by itself the next time the dialog opens or makes a task. So none is opened meanwhile,
// and the buttons say so.
test('opens nothing over the task it creates while that is deleted', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Mistake');
    const release = await hold(page, 'v2/task-deletions');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    for (const name of ['Change Parent', 'Add Subtask', 'Quick Add']) {
        const button = dialog(page).getByRole('button', { name });
        await expect(button).toBeDisabled();
        await button.click({ force: true });
    }
    // As long as one would take to open.
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);
    release();
    await expect.poll(() => repository.deletes.length).toBe(1);
    await expect(dialog(page)).toBeHidden();

    await createTask(page, 'Next');
    await page.waitForTimeout(500);
    await expect(page.getByRole('dialog')).toHaveCount(1);
});

test('closes on Escape until something is typed, and then only on Cancel', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();

    await openNewTask(page);
    await title(page).fill('Draft');
    await page.keyboard.press('Escape');
    await expect(title(page)).toHaveValue('Draft');
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
});

// The task view shades itself while its tasks load. Vuetify drew a dialog or a menu opened over a
// v-overlay just above it, which put them under the app bar and the drawer.
test('opens above the app bar and the drawer while the task view loads', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    let open = () => {};
    const loaded = new Promise<void>((resolve) => {
        open = resolve;
    });
    await page.route(`${API_URL}v2/entries**`, async (route) => {
        await loaded;
        await route.fallback();
    });
    await page.goto('/tasks-next/_/descendants/status');
    // Shaded, with the tasks still on their way.
    await expect(page.getByRole('progressbar')).toBeVisible();
    await openNewTask(page);
    open();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
});

// A save takes a moment, and a draft opened while it runs is not the one it was for.
test('leaves a draft opened during an earlier save open when that save ends', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    // Holds each write back, as a slow connection would, before the mock backend takes it.
    await page.route(`${API_URL}v2/tasks`, async (route) => {
        if (route.request().method() === 'POST') {
            await new Promise((resolve) => setTimeout(resolve, 1500));
        }
        await route.fallback();
    });
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('First');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(dialog(page)).toBeHidden();

    await openNewTask(page);
    await title(page).fill('Second');
    await expect(page.locator('.v-snackbar', { hasText: 'Task "First" created successfully!' })).toBeVisible();
    // Past the dialog's closing transition, which would keep the field in the page for a moment
    // even if the save had closed it.
    await page.waitForTimeout(1000);
    await expect(dialog(page)).toBeVisible();
    await expect(title(page)).toHaveValue('Second');
});

// So does a deletion of the task made, which is not said to be made as the dialog closes on it.
test('leaves a draft opened during an earlier deletion open when that deletion ends', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Mistake');
    const [{ path }] = repository.taskCreations[0];
    const release = await hold(page, 'v2/task-deletions');
    await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Close', exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    expect(await saysCreated(page)).toBe(false);

    await openNewTask(page);
    await title(page).fill('Second');
    release();
    await expect.poll(() => repository.deletes).toEqual([path]);
    // Past the dialog's closing transition, as above.
    await page.waitForTimeout(1000);
    await expect(dialog(page)).toBeVisible();
    await expect(title(page)).toHaveValue('Second');
    expect(await saysCreated(page)).toBe(false);
});

// And a move of it, which holds back the saves of the task moved, not those of the next draft.
test('creates a draft opened during an earlier move while that move runs', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await createTask(page, 'Subtask');
    const release = await hold(page, 'v2/task-moves');
    await dialog(page).getByRole('button', { name: 'Change Parent' }).click();
    const mover = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Move Here' }) });
    await mover.getByRole('treeitem', { name: 'Project' }).click();
    await mover.getByRole('button', { name: 'Move Here' }).click();
    await dialog(page).getByRole('button', { name: 'Close', exact: true }).click();
    await expect(dialog(page)).toBeHidden();

    await openNewTask(page);
    await title(page).fill('Second');
    await expect(saving(page)).toHaveAttribute('aria-hidden', 'true');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.taskCreations.length).toBe(2);
    release();
    await expect.poll(() => repository.moves.length).toBe(1);
});

test('creates the task under the parent chosen for it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Subtask');

    await chooseParent(page, async (parents) => {
        // It starts at the root, where the drawer puts a task, so choosing that again is no choice.
        await expect(parents.getByRole('button', { name: 'Choose', exact: true })).toBeDisabled();
        await parents.getByRole('treeitem', { name: 'Project' }).click();
    });
    await expect(dialog(page).locator('.editor-title')).toHaveText('New subtask of "Project"');

    // Back to the root, from the parent chosen last.
    await chooseParent(page, async (parents) => {
        await expect(parents.locator('.v-list-item--active')).toContainText('Project');
        await parents.getByText('Root (No Parent)').click();
    });
    await expect(dialog(page).locator('.editor-title')).toHaveText('New task');

    await chooseParent(page, (parents) => parents.getByRole('treeitem', { name: 'Project' }).click());
    await expect(title(page)).toHaveValue('Subtask');
    await dialog(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect.poll(() => repository.writes.map((write) => write.path))
        .toEqual([expect.stringMatching(new RegExp(`^\\.tasks/${PROJECT}/[0-9a-f-]{36}\\.md$`))]);
});

// A date picked is still in its picker, which is drawn outside the dialog, over it. Here rather than
// beside the editor's other Ctrl+S tests, whose fixed clock keeps the picker from opening: the day
// is the 10th of whatever month it opens on. The first one: the six weeks it draws can run on to
// the next month's 10th, as November 2026's do, but never reach back to the month before's.
test('creates a task with Ctrl+S from a date picker', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/');
    await openNewTask(page);
    await title(page).fill('Write the review');
    await dialog(page).getByRole('textbox', { name: 'Due date (soft target)', exact: true }).click();
    const day = page.locator('.v-date-picker').getByRole('button', { name: / 10, \d{4}$/ }).first();
    await day.click();
    await expect(day).toBeFocused();
    await page.keyboard.press('Control+s');
    await expect.poll(() => repository.writes.filter((write) => TASK.test(write.path)).length).toBe(1);
    expect(repository.writes.find((write) => TASK.test(write.path))!.content).toMatch(/due_by: \d{4}-\d{2}-10\n/);
});

// The assessment's menu is drawn outside the dialog, whose focus trap took Tab from the menu back
// to the dialog's first button. The menu keeps its own, so its suggestions can be reached and
// added from the keyboard.
test('adds an assessment suggestion to the note from the keyboard', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/assess-task`, (route) => route.fulfill({
        json: { quality_score: 6, feedback: '', suggestions: [], note_suggestions: ['## Scope'] },
    }));
    await page.goto('/note/projects/plan.md');
    await openNewTask(page);
    await title(page).fill('Write the review');
    const chip = dialog(page).getByRole('button', { name: 'Task assessment: 6.0 out of 10' });
    await chip.focus();
    await page.keyboard.press('Enter');
    const add = page.locator('.assessment').getByRole('button', { name: 'Add to note' });
    await expect(add).toBeVisible();
    // The stars above it are read-only, and take no Tab.
    await page.keyboard.press('Tab');
    await expect(add).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(dialog(page).locator('.cm-content')).toHaveText('## Scope');
});
