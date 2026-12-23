import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

// An action's result goes in the place of what was selected, some seconds after it was asked for: by
// then the text can have been left for another, or changed.
function task(title: string, body: string): string {
    return `---\ntask:\n  status:\n    kind: todo\n---\n\n# ${title}\n\n${body}\n`;
}

const NOTES = {
    '.mory/ai-actions.toml': '[fix]\nname = "Fix"\nprompt = "Fix {{input}}"\n',
    'plan.md': '# Plan\n\nAsk for figures.\n',
    'other.md': '# Other\n\nBook a train.\n',
    [`.tasks/${uuid(1)}.md`]: task('Report', 'Ask for figures.'),
    [`.tasks/${uuid(2)}.md`]: task('Travel', 'Book a train.'),
};

const FINISHED = '"Fix" finished after its text was left or changed, so its result was not put in.';

function editor(page: Page): Locator {
    return page.locator('.cm-content, textarea.simple-editor');
}

async function expectText(page: Page, text: string | RegExp): Promise<void> {
    const shown = expect.poll(() => editor(page).evaluate((element) => {
        if (element instanceof HTMLTextAreaElement) {
            return element.value;
        }
        return [...element.querySelectorAll('.cm-line')].map((line) => line.textContent).join('\n');
    }));
    await (typeof text === 'string' ? shown.toBe(text) : shown.toMatch(text));
}

// A move within the app, as a link or a click on an event alarm makes, rather than a load of the page.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
}

function notice(page: Page): Locator {
    return page.locator('.v-snackbar').filter({ hasText: '"Fix" ' });
}

async function showEditor(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expect(editor(page)).toBeVisible();
}

// Answers the action once told to, with RESULT or a failure.
async function holdAnswer(page: Page): Promise<(status?: number) => Promise<void>> {
    let release = (_status: number): void => {};
    const released = new Promise<number>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/ai-action`, async (route) => {
        const status = await released;
        await route.fulfill({ status, json: { text: 'RESULT' } });
    });
    return async (status = 200) => {
        const answered = page.waitForResponse(/v2\/ai-action$/);
        release(status);
        await answered;
    };
}

async function runFix(page: Page): Promise<void> {
    await page.getByTitle('AI Actions').click();
    const action = page.getByRole('listitem').filter({ hasText: /^Fix$/ });
    await action.click();
    // Until it has closed, the menu takes the keys pressed.
    await expect(action).toBeHidden();
}

// Runs it on the last line of the note, up to the full stop, and leaves it running.
async function fixLastLine(page: Page): Promise<void> {
    await editor(page).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Shift+Home');
    const asked = page.waitForRequest(/v2\/ai-action$/);
    await runFix(page);
    expect((await asked).postDataJSON()).toEqual({ prompt: 'Fix Ask for figures' });
}

async function openPlan(page: Page): Promise<void> {
    await page.goto('/note/plan.md');
    await expect(page).toHaveTitle(/^Plan /);
    await showEditor(page);
}

for (const simple of [false, true]) {
    test.describe(`in the ${simple ? 'simple' : 'rich'} editor`, () => {
        test.beforeEach(async ({ context }) => {
            await context.addInitScript((value) => {
                localStorage.setItem('use-simple-editor', JSON.stringify(value));
                const copied: string[] = [];
                Object.assign(window, { copied });
                Object.defineProperty(navigator, 'clipboard', {
                    value: {
                        writeText: async (text: string) => {
                            copied.push(text);
                        },
                    },
                });
            }, simple);
            await mockBackend(context, NOTES);
        });

        test('puts the result in the note it was asked for in', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await answer();
            await expectText(page, '# Plan\n\nRESULT.\n');
            await expect(notice(page)).toHaveCount(0);
        });

        test('keeps the result out of the note moved to, and hands it over', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await push(page, '/note/other.md');
            await expect(page).toHaveTitle(/^Other /);
            await showEditor(page);
            // Nothing runs for this one, so it is there to edit.
            await editor(page).focus();
            await page.keyboard.press('ControlOrMeta+End');
            await page.keyboard.insertText('typed');
            await expectText(page, '# Other\n\nBook a train.\ntyped');

            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            await expectText(page, '# Other\n\nBook a train.\ntyped');
            await notice(page).getByRole('button', { name: 'Copy' }).click();
            await expect(notice(page)).toHaveCount(0);
            expect(await page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual(['RESULT']);
        });

        test('hands over a result that comes while the next note is read', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            let read = (): void => {};
            const released = new Promise<void>((resolve) => {
                read = resolve;
            });
            await page.route(`${API_URL}v2/files/other.md`, async (route) => {
                await released;
                await route.fallback();
            });
            await push(page, '/note/other.md');
            await expect(page).toHaveURL(/other\.md$/);
            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            read();
            await expect(page).toHaveTitle(/^Other /);
            await expect(notice(page)).toContainText(FINISHED);
        });

        test('hands over a result that comes in another view', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await push(page, '/files');
            await expect(page.getByTitle('AI Actions')).toHaveCount(0);
            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            await notice(page).getByRole('button', { name: 'Close' }).click();
            await expect(notice(page)).toHaveCount(0);
        });

        test('says of an action that failed once its note was left', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await push(page, '/files');
            await expect(page.getByTitle('AI Actions')).toHaveCount(0);
            await answer(500);
            await expect(notice(page)).toContainText('"Fix" failed after its text was left or changed');
            await expect(notice(page).getByRole('button', { name: 'Copy' })).toHaveCount(0);
        });

        // moried gives a new note its `created_at` as it is saved, above all of it.
        test('puts the result where its text is by now in a new note saved meanwhile', async ({ page }) => {
            await page.goto('/note/new.md?mode=create');
            await expect(editor(page)).toBeVisible();
            await expect(page).toHaveTitle(/^new\.md /);
            await editor(page).focus();
            await page.keyboard.press('ControlOrMeta+End');
            await page.keyboard.insertText('\n\nAsk for figures.\n');
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await page.keyboard.press('ControlOrMeta+s');
            await expectText(page, /^---\ncreated_at: /);
            await answer();
            await expectText(page, /^---\ncreated_at: [-0-9]+ [+:0-9]+\ntags:\nevents:\n---\n\n# new\.md\n\nRESULT\.\n$/);
            await expect(notice(page)).toHaveCount(0);
        });

        test('leaves the text of a note changed upstream and read again meanwhile', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await page.route(`${API_URL}v2/files/plan.md`, (route) => route.fulfill({ body: '# Plan\n\nAsk for all the figures.\n', contentType: 'text/plain' }));
            await page.getByRole('button', { name: 'Reload', exact: true }).click();
            await expectText(page, '# Plan\n\nAsk for all the figures.\n');
            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            await expectText(page, '# Plan\n\nAsk for all the figures.\n');
        });

        // A click on an event alarm moves under the dialog.
        test('keeps what was typed for one note out of the one moved to under the dialog', async ({ page }) => {
            await openPlan(page);
            const answer = await holdAnswer(page);
            await editor(page).focus();
            await page.keyboard.press('ControlOrMeta+End');
            await runFix(page);
            await page.getByRole('dialog').getByRole('textbox', { name: 'Input' }).fill('this');
            await push(page, '/note/other.md');
            await expect(page).toHaveTitle(/^Other /);
            await page.getByRole('dialog').getByRole('button', { name: 'Run' }).click();
            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            await showEditor(page);
            await expectText(page, '# Other\n\nBook a train.\n');
        });

        test('keeps the result out of the task opened next', async ({ page }) => {
            const list = '/tasks-next/_/descendants/status';
            await page.goto(`${list}?task=${uuid(1)}`);
            const dialog = page.getByRole('dialog');
            await expect(dialog.getByLabel('Title').first()).toHaveValue('Report');
            await expectText(page, 'Ask for figures.\n');
            const answer = await holdAnswer(page);
            await fixLastLine(page);
            await push(page, `${list}?task=${uuid(2)}`);
            await expect(dialog.getByLabel('Title').first()).toHaveValue('Travel');
            await expectText(page, 'Book a train.\n');
            await answer();
            await expect(notice(page)).toContainText(FINISHED);
            await expectText(page, 'Book a train.\n');
        });
    });
}
