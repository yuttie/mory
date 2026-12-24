import { expect, test } from '@playwright/test';
import type { BrowserContext, Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

function task(title: string, body: string): string {
    return `---\ntask:\n  status:\n    kind: todo\n---\n\n# ${title}\n\n${body}\n`;
}

const FILES = {
    'plan.md': '# Plan\n',
    'other.md': '# Other\n',
    // What the plan holds once "typed" is added to it.
    'same.md': '# Plan\ntyped',
    'broken.md': '# Broken\n',
    'week.template': '# Week\n',
    [`.tasks/${uuid(1)}.md`]: task('Report', 'Ask for figures.'),
    [`.tasks/${uuid(2)}.md`]: task('Travel', 'Book a train.'),
};

const EDITORS = {
    rich: { config: {}, undo: 'ControlOrMeta+z', redo: 'ControlOrMeta+Shift+Z' },
    simple: { config: { 'use-simple-editor': true }, undo: 'ControlOrMeta+z', redo: 'ControlOrMeta+Shift+Z' },
    Vim: { config: { 'editor-keybinding': 'vim' }, undo: 'u', redo: 'Control+r' },
};
type Name = keyof typeof EDITORS;

async function configure(context: BrowserContext, name: Name): Promise<void> {
    await context.addInitScript((config) => {
        for (const [key, value] of Object.entries(config)) {
            localStorage.setItem(key, JSON.stringify(value));
        }
    }, EDITORS[name].config);
}

function editor(page: Page): Locator {
    return page.locator('.cm-content, textarea.simple-editor');
}

async function expectText(page: Page, text: string): Promise<void> {
    await expect.poll(() => editor(page).evaluate((element) => {
        if (element instanceof HTMLTextAreaElement) {
            return element.value;
        }
        return [...element.querySelectorAll('.cm-line')].map((line) => line.textContent).join('\n');
    })).toBe(text);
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

async function showEditor(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(editor(page)).toBeVisible();
}

// As one input, so that it is one step to undo however slowly the test runs.
async function addAtEnd(page: Page, name: Name, text: string): Promise<void> {
    await editor(page).focus();
    if (name === 'Vim') {
        await page.keyboard.press('Shift+G');
        await page.keyboard.press('Shift+A');
        await page.keyboard.insertText(text);
        await page.keyboard.press('Escape');
        return;
    }
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.insertText(text);
}

async function press(page: Page, key: string, times = 1): Promise<void> {
    await editor(page).focus();
    for (let i = 0; i < times; i += 1) {
        await page.keyboard.press(key);
    }
}

async function expectNothingOfAnother(page: Page, name: Name, text: string): Promise<void> {
    await expectText(page, text);
    // More often than there was anything to go over. Redo before undo as well as after: an undo
    // takes the place of what there was to redo, and one that shows nothing can still leave a step
    // that a redo then puts in.
    for (const key of ['redo', 'undo', 'redo'] as const) {
        await press(page, EDITORS[name][key], 3);
        await expectText(page, text);
    }
}

// The plan with "typed" added and saved.
async function editPlan(page: Page, name: Name): Promise<void> {
    await page.goto('/note/plan.md');
    await showEditor(page);
    await expectText(page, '# Plan\n');
    await addAtEnd(page, name, 'typed');
    // There is something to save from when the view has the text until it is saved. Moving on in
    // between is asked about first. A disabled icon button has a class alone, not the attribute.
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
    await page.keyboard.press('ControlOrMeta+s');
    await expect(save).toHaveClass(/v-icon-btn--disabled/);
}

for (const name of Object.keys(EDITORS) as Name[]) {
    test.describe(`the ${name} editor`, () => {
        test.beforeEach(async ({ context }) => {
            await configure(context, name);
        });

        test('undoes and redoes within a note, over its save', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await press(page, EDITORS[name].undo);
            await expectText(page, '# Plan\n');
            await press(page, EDITORS[name].redo);
            await expectText(page, '# Plan\ntyped');
            // As far back as the note was read, and no further.
            await press(page, EDITORS[name].undo, 3);
            await expectText(page, '# Plan\n');
        });

        test('undoes in a note given another name', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await page.getByRole('button', { name: 'Rename' }).click();
            const dialog = page.getByRole('dialog');
            await dialog.getByRole('textbox', { name: 'New name' }).fill('project.md');
            await dialog.getByRole('button', { name: 'Rename', exact: true }).click();
            await expect(page).toHaveURL(/project\.md$/);
            await expect(dialog).toBeHidden();
            await press(page, EDITORS[name].undo);
            await expectText(page, '# Plan\n');
        });

        test('keeps undo and redo out of the note before', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await push(page, '/note/other.md');
            await showEditor(page);
            await expectNothingOfAnother(page, name, '# Other\n');

            // Left with something to redo, and nothing to undo.
            await addAtEnd(page, name, 'typed');
            await press(page, EDITORS[name].undo);
            await expectText(page, '# Other\n');
            await push(page, '/note/plan.md');
            await showEditor(page);
            await expectNothingOfAnother(page, name, '# Plan\ntyped');
        });

        test('keeps undo out of the note before one that reads the same', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await push(page, '/note/same.md');
            await expect(page.getByRole('banner')).toContainText('Plan');
            await showEditor(page);
            await expectNothingOfAnother(page, name, '# Plan\ntyped');
        });

        test('keeps undo in a new note out of the one before', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await push(page, '/note/new.md?mode=create');
            await expect(editor(page)).toBeFocused();
            await expectNothingOfAnother(page, name, '---\ntags:\nevents:\n---\n\n# new.md');
        });

        test('keeps undo in a note begun from a template out of the one before', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await editPlan(page, name);
            await push(page, '/note/new.md?mode=create&template=week.template');
            await expectText(page, '# Week\n');
            await expect(editor(page)).toBeFocused();
            await expectNothingOfAnother(page, name, '# Week\n');
        });

        test('keeps undo out of the note before one that cannot be read', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await page.route(`${API_URL}v2/files/broken.md`, (route) => route.fulfill({ status: 500 }));
            await editPlan(page, name);
            await push(page, '/note/broken.md');
            await showEditor(page);
            await expectNothingOfAnother(page, name, '');
        });

        test('keeps undo in a task out of the one before', async ({ context, page }) => {
            await mockBackend(context, FILES);
            await page.goto(`/tasks-next/_/descendants/status?task=${uuid(1)}`);
            const title = page.getByRole('textbox', { name: 'Title', exact: true });
            await expect(title).toHaveValue('Report');
            await expectText(page, 'Ask for figures.\n');
            await addAtEnd(page, name, 'typed');
            await press(page, EDITORS[name].undo);
            await expectText(page, 'Ask for figures.\n');

            await push(page, `/tasks-next/_/descendants/status?task=${uuid(2)}`);
            await expect(title).toHaveValue('Travel');
            await expectNothingOfAnother(page, name, 'Book a train.\n');
        });
    });
}
