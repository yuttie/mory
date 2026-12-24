import { expect, test } from '@playwright/test';
import type { BrowserContext, Locator, Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';
import { CREATED_AT } from './creation';

// A text the editor is given from outside, as moried's answer to a save or a note read again, leaves the
// cursor, what is selected, what is folded and the lines shown in the text they were in.

const EDITORS = {
    rich: {},
    simple: { 'use-simple-editor': true },
    Vim: { 'editor-keybinding': 'vim' },
};
type Name = keyof typeof EDITORS;

async function configure(context: BrowserContext, name: Name): Promise<void> {
    await context.addInitScript((config) => {
        for (const [key, value] of Object.entries(config)) {
            localStorage.setItem(key, JSON.stringify(value));
        }
    }, EDITORS[name]);
}

function editor(page: Page): Locator {
    return page.locator('.cm-content, textarea.simple-editor');
}

function textIn(page: Page): Promise<string> {
    return editor(page).evaluate((element) => {
        if (element instanceof HTMLTextAreaElement) {
            return element.value;
        }
        return [...element.querySelectorAll('.cm-line')].map((line) => line.textContent).join('\n');
    });
}

async function expectText(page: Page, text: string): Promise<void> {
    await expect.poll(() => textIn(page)).toBe(text);
}

async function expectPart(page: Page, part: string): Promise<void> {
    await expect.poll(() => textIn(page)).toContain(part);
}

async function open(page: Page, path: string, text: string): Promise<void> {
    await page.goto(`/note/${path}`);
    await page.getByRole('button', { name: 'Editor and viewer', exact: true }).click();
    await expectPart(page, text);
}

// Written as from another device, and then read again, by a press that leaves the focus in the text: given
// back past CodeMirror, it can bring along what the browser had selected at that place before.
async function reloadWith(page: Page, path: string, content: string): Promise<void> {
    await page.evaluate(async ([url, content]) => {
        await fetch(url, { method: 'PUT', body: JSON.stringify({ Save: { content, message: 'Elsewhere' } }) });
    }, [`${API_URL}notes/${path}`, content]);
    await page.getByTitle('Reload').dispatchEvent('click');
}

for (const name of Object.keys(EDITORS) as Name[]) {
    test.describe(`the ${name} editor`, () => {
        test.beforeEach(async ({ context }) => {
            await configure(context, name);
        });

        test('goes on where the reader types as a new note is given its creation time', async ({ context, page }) => {
            await mockBackend(context, {});
            await page.goto('/note/plan.md?mode=create');
            await expectText(page, '---\ntags:\nevents:\n---\n\n# plan.md');
            await expect(editor(page)).toBeFocused();
            await page.keyboard.press(name === 'Vim' ? 'Shift+G' : 'ControlOrMeta+End');
            if (name === 'Vim') {
                await page.keyboard.press('Shift+A');
            }
            await page.keyboard.type(' for .');
            await page.keyboard.press('ArrowLeft');
            await page.keyboard.press('ControlOrMeta+s');
            await expectPart(page, `created_at: ${CREATED_AT}`);
            await page.keyboard.type('May');
            await expectText(page, `---\ncreated_at: ${CREATED_AT}\ntags:\nevents:\n---\n\n# plan.md for May.`);
            if (name !== 'Vim') {
                // Vim goes back over a whole insertion, begun before the save.
                await page.keyboard.press('ControlOrMeta+z');
                await expectText(page, `---\ncreated_at: ${CREATED_AT}\ntags:\nevents:\n---\n\n# plan.md for .`);
            }
        });
    });
}

for (const name of ['rich', 'simple'] as const) {
    test.describe(`the ${name} editor`, () => {
        test.beforeEach(async ({ context }) => {
            await configure(context, name);
        });

        test('goes on after what was typed while a save was under way, as the next is answered', async ({ context, page }) => {
            const repository = await mockBackend(context, {});
            let answer = (): void => {};
            const answered = new Promise<void>((resolve) => {
                answer = resolve;
            });
            await page.route(`${API_URL}notes/plan.md`, async (route) => {
                if (route.request().method() === 'PUT') {
                    await answered;
                }
                await route.fallback();
            });
            await page.goto('/note/plan.md?mode=create');
            await expect(editor(page)).toBeFocused();
            await page.keyboard.press('ControlOrMeta+End');
            await page.keyboard.type(' for .');
            await page.keyboard.press('ArrowLeft');
            await page.keyboard.press('ControlOrMeta+s');
            await page.keyboard.type('May');
            answer();
            await expect.poll(() => repository.writes).toHaveLength(1);
            await expect(page).not.toHaveURL(/mode=create/);
            await expectText(page, '---\ntags:\nevents:\n---\n\n# plan.md for May.');
            await page.keyboard.press('ControlOrMeta+s');
            await expectPart(page, `created_at: ${CREATED_AT}`);
            await page.keyboard.type(' and June');
            await expectText(page, `---\ncreated_at: ${CREATED_AT}\ntags:\nevents:\n---\n\n# plan.md for May and June.`);
        });

        test('keeps what is selected in a note read again, changed above it and below', async ({ context, page }) => {
            await mockBackend(context, { 'shopping.md': '# Shopping\n\nBuy bread.\n\nBuy tea.\n' });
            await open(page, 'shopping.md', 'Buy bread.');
            await editor(page).focus();
            await page.keyboard.press('ControlOrMeta+Home');
            for (const key of ['ArrowDown', 'ArrowDown', 'End', 'ArrowLeft']) {
                await page.keyboard.press(key);
            }
            // "bread", from its end to its start.
            for (let i = 0; i < 5; i += 1) {
                await page.keyboard.press('Shift+ArrowLeft');
            }
            const changed = (what: string) => `# Shopping\n\nFor May.\n\nBuy ${what}.\n\nBuy green tea.\n`;
            await reloadWith(page, 'shopping.md', changed('bread'));
            await expectText(page, changed('bread'));
            // Which moves the end the selection was drawn to, its first letter.
            await page.keyboard.press('Shift+ArrowRight');
            await page.keyboard.type('utte');
            await expectText(page, changed('butte'));
        });
    });
}

test.describe('the rich editor', () => {
    const LINES = Array.from({ length: 200 }, (_, i) => `Line ${i + 1}.`);

    test('shows the same lines as a note is given back its creation time', async ({ context, page }) => {
        await mockBackend(context, { 'long.md': `---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n${LINES.join('\n')}\n` });
        await open(page, 'long.md', 'Line 1.');
        await editor(page).focus();
        await page.keyboard.press('ControlOrMeta+Home');
        for (const key of ['ArrowDown', 'Shift+ArrowDown', 'Delete', 'ControlOrMeta+End']) {
            await page.keyboard.press(key);
        }
        const last = page.locator('.cm-line', { hasText: 'Line 200.' });
        await expect(last).toBeInViewport();
        const save = page.getByRole('button', { name: 'Save', exact: true });
        await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
        await page.keyboard.press('ControlOrMeta+s');
        await expect(save).toHaveClass(/v-icon-btn--disabled/);
        // Long enough to be drawn anew, scrolled or not.
        await page.waitForTimeout(300);
        await expect(last).toBeInViewport();
        await page.keyboard.press('ControlOrMeta+Home');
        await expect(page.locator('.cm-line').nth(1)).toHaveText('created_at: 2026-10-04 14:05:12+09:00');
    });

    test('keeps folded what is folded in a note read again', async ({ context, page }) => {
        const before = '# Plan\n\n## One\n\nFirst.\n\n## Two\n\nSecond.\n';
        await mockBackend(context, { 'plan.md': before });
        await open(page, 'plan.md', 'First.');
        await page.locator('.cm-foldGutter').getByTitle('Fold line').filter({ visible: true }).nth(1).click();
        await expect(editor(page)).not.toContainText('First.');
        await reloadWith(page, 'plan.md', `${before.replace('# Plan\n', '# Plan\n\nFor May.\n')}\nThird.\n`);
        await expect(editor(page)).toContainText('Third.');
        await expect(editor(page)).not.toContainText('First.');
        await expect(editor(page)).toContainText('Second.');
    });

    test('keeps each of several selections as a new note is saved', async ({ context, page }) => {
        await mockBackend(context, {});
        await page.goto('/note/tea.md?mode=create');
        await expect(editor(page)).toBeFocused();
        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.type('tea, green tea');
        for (let i = 0; i < 3; i += 1) {
            await page.keyboard.press('Shift+ArrowLeft');
        }
        // The next that reads the same, from the start of the text again.
        await page.keyboard.press('ControlOrMeta+d');
        await expect(page.locator('.cm-selectionBackground')).toHaveCount(2);
        await page.keyboard.press('ControlOrMeta+s');
        await expectPart(page, `created_at: ${CREATED_AT}`);
        await page.keyboard.type('pears');
        await expectText(page, `---\ncreated_at: ${CREATED_AT}\n---\n\npears, green pears`);
    });
});
