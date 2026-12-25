import { expect, test, type BrowserContext, type Locator, type Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

// An occurrence is offered in moried's zone and, as the calendar draws a rule, marked on the reader's
// clock.
test.use({ timezoneId: 'Asia/Tokyo' });

const CALENDARS = `categories:
  meeting:
    name: "[MTG] {{name}}"
  holiday:
    color: green
`;

const NOTE = `---
tags: [work]
events:
  Weekly:
    start: 2026-12-23 10:00:00+09:00
    categori: meeting
    category: metting
---

# Weekly
`;

async function openEditor(page: Page, path: string): Promise<void> {
    await page.goto(`/note/${path}`);
    await expect(page.getByRole('progressbar')).toBeHidden();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await expect(page.locator('.cm-content')).toBeVisible();
}

// The panes are still taking their places as an editor opens, and a line that moves between the press
// and the release makes a selection of the click, which Vim takes for its visual mode.
async function clickLine(page: Page, index: number): Promise<void> {
    await expect(async () => {
        await page.locator('.cm-line').nth(index).click();
        const cursor = await page.locator('.cm-content').evaluate((content) => {
            const { state } = (content as unknown as { cmTile: { root: { view: { state: { doc: { lineAt(at: number): { number: number } }, selection: { main: { head: number, empty: boolean } } } } } } }).cmTile.root.view;
            return state.selection.main.empty ? state.doc.lineAt(state.selection.main.head).number - 1 : null;
        });
        expect(cursor).toBe(index);
    }).toPass();
}

async function openMetadata(page: Page): Promise<Locator> {
    await page.getByRole('button', { name: 'Show metadata and contents' }).click();
    await page.getByRole('button', { name: 'Metadata', exact: true }).click();
    return page.locator('.v-expansion-panel.metadata');
}

test('marks a mistake in the frontmatter where it is, and says it beside the note', async ({ context, page }) => {
    await mockBackend(context, { 'weekly.md': NOTE, '.mory/calendars.yaml': CALENDARS }, { zone: 'Asia/Tokyo' });
    await openEditor(page, 'weekly.md');

    await expect(page.locator('.cm-lintRange-warning')).toHaveText('categori');
    await expect(page.locator('.cm-lintRange-error')).toHaveText('metting');
    await expect(page.locator('.cm-lineNumbers .cm-line-with-warning')).toHaveText('6');
    await expect(page.locator('.cm-lineNumbers .cm-line-with-error')).toHaveText('7');
    await page.locator('.cm-lintRange-error').hover();
    await expect(page.locator('.cm-tooltip-lint')).toHaveText('Invalid category "metting" of "Weekly". Did you mean meeting?');

    await openMetadata(page);
    await expect(page.locator('.problems li')).toHaveText([
        'Line 6: categori is no key mory reads here.',
        'Line 7: Invalid category "metting" of "Weekly". Did you mean meeting?',
    ]);

    // Mended, both are gone.
    await page.locator('.cm-lintRange-error').dblclick();
    await page.keyboard.type('meeting');
    await page.locator('.cm-lintRange-warning').dblclick();
    await page.keyboard.type('note');
    await expect(page.locator('.cm-lintRange')).toHaveCount(0);
    await expect(page.locator('.cm-line-with-error, .cm-line-with-warning')).toHaveCount(0);
    await expect(page.locator('.problems')).toHaveCount(0);
});

// How far apart the colours of a text and of what is behind it are, as WCAG measures it.
function contrast(text: Locator): Promise<number> {
    return text.evaluate((element) => {
        const parts = (color: string) => (color.match(/[\d.]+/g) ?? []).map(Number);
        let behind: Element | null = element;
        while (behind !== null && parts(getComputedStyle(behind).backgroundColor)[3] === 0) {
            behind = behind.parentElement;
        }
        const luminance = (color: string) => {
            const [red, green, blue] = parts(color).map((part) => part / 255).map((part) => part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4);
            return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
        };
        const [darker, lighter] = [getComputedStyle(element).color, behind === null ? 'rgb(255, 255, 255)' : getComputedStyle(behind).backgroundColor]
            .map(luminance)
            .sort((a, b) => a - b);
        return (lighter + 0.05) / (darker + 0.05);
    });
}

for (const theme of ['default', 'one-dark']) {
    test(`numbers a line with a mistake in a colour that can be read in the ${theme} theme`, async ({ context, page }) => {
        await context.addInitScript((value) => localStorage.setItem('editor-theme', JSON.stringify(value)), theme);
        await mockBackend(context, { 'weekly.md': NOTE, '.mory/calendars.yaml': CALENDARS }, { zone: 'Asia/Tokyo' });
        await openEditor(page, 'weekly.md');
        const numbers = [page.locator('.cm-lineNumbers .cm-line-with-warning'), page.locator('.cm-lineNumbers .cm-line-with-error')];
        // On the gutter, and where the cursor is, whose line has a background of its own.
        for (const [cursorAt, active] of [[0, []], [5, [0]], [6, [1]]] as const) {
            await clickLine(page, cursorAt);
            for (const [i, number] of numbers.entries()) {
                await expect(number).toHaveClass((active as readonly number[]).includes(i) ? /cm-activeLineGutter/ : /^(?!.*cm-activeLineGutter)/);
                expect(await contrast(number)).toBeGreaterThanOrEqual(4.5);
            }
        }
        const metadata = await openMetadata(page);
        for (const severity of ['warning', 'error']) {
            expect(await contrast(metadata.locator(`.problems .${severity}`))).toBeGreaterThanOrEqual(4.5);
        }
    });
}

test('marks nothing in a file that is no note', async ({ context, page }) => {
    await mockBackend(context, { 'settings.yaml': '---\ntag: a\nevents: 5\n---\nmore: 1\n' });
    await page.goto('/note/settings.yaml');
    await expect(page.locator('.cm-content')).toContainText('events: 5');
    // Longer than the editor waits before it checks.
    await page.waitForTimeout(1000);
    await expect(page.locator('.cm-lintRange')).toHaveCount(0);

    // Nor is it said to hold no mistakes, as nothing looked for any.
    const panel = await openMetadata(page);
    await expect(panel.locator('.metadata-content')).toContainText('"events": 5');
    await expect(panel.locator('.v-expansion-panel-title .text-success')).toHaveCount(0);
});

test('says beside a file that is no note that its YAML does not read', async ({ context, page }) => {
    await mockBackend(context, { 'settings.yaml': '---\ntag: [a\n---\nmore: 1\n' });
    await page.goto('/note/settings.yaml');
    const panel = await openMetadata(page);
    await expect(panel).toContainText('Flow sequence in block collection must be');
    await expect(panel.locator('.v-expansion-panel-title .text-error')).toBeVisible();
});

test('says beside the note that its frontmatter is never closed', async ({ context, page }) => {
    await mockBackend(context, { 'open.md': '---\ntags: [work]\n\n# Open\n' });
    await page.goto('/note/open.md');
    await openMetadata(page);
    await expect(page.locator('.problems li')).toHaveText(['Line 1: The frontmatter has no --- line to end it, so nothing reads it.']);
});

// JSON, which the panel shows the values in, has no way to write one.
test('says beside the note that a value holds itself, in place of what it held', async ({ context, page }) => {
    await mockBackend(context, { 'a.md': '---\nx: &x\n  a: 1234\n---\n\n# A\n' });
    await openEditor(page, 'a.md');
    await openMetadata(page);
    await expect(page.locator('.metadata-content')).toContainText('1234');
    await clickLine(page, 2);
    await page.keyboard.press('End');
    for (let i = 0; i < 4; i += 1) {
        await page.keyboard.press('Backspace');
    }
    await page.keyboard.type('*x');
    await expect(page.locator('.problems li')).toHaveText([/^Line 3: \*x is inside what it names/]);
    await expect(page.locator('.metadata-content')).toHaveCount(0);
});

test('marks a task without frontmatter at its first line, and says it beside the note', async ({ context, page }) => {
    const path = `.tasks/${uuid(1)}.md`;
    await mockBackend(context, { [path]: '# Write\n\nBody\n' });
    await openEditor(page, path);
    await expect(page.locator('.cm-lintRange-warning')).toHaveText('# Write');
    await openMetadata(page);
    await expect(page.locator('.problems li')).toHaveText([
        'Line 1: Has no frontmatter, so no task: block. The task tree draws it as Backlog; list_tasks gives it no status.',
    ]);
});

// The editor's text up to the cursor, which is where what is offered goes.
function beforeCursor(page: Page): Promise<string> {
    return page.locator('.cm-content').evaluate((content) => {
        const { state } = (content as unknown as { cmTile: { root: { view: { state: { doc: { sliceString(from: number, to: number): string }, selection: { main: { head: number } } } } } } }).cmTile.root.view;
        return state.doc.sliceString(0, state.selection.main.head);
    });
}

const offers = (page: Page): Locator => page.locator('.cm-tooltip-autocomplete li .cm-completionLabel');

async function pressOnOffers(page: Page, key: string): Promise<void> {
    // CodeMirror gives the list no key for a moment after it comes up, so as not to catch one typed.
    await page.waitForTimeout(100);
    await page.keyboard.press(key);
}

async function take(page: Page, label: string): Promise<void> {
    await expect(page.locator('.cm-tooltip-autocomplete li[aria-selected] .cm-completionLabel')).toHaveText(label);
    await pressOnOffers(page, 'Enter');
}

async function useBinding(context: BrowserContext, binding: string): Promise<void> {
    await context.addInitScript((value) => {
        window.localStorage.setItem('editor-keybinding', JSON.stringify(value));
    }, binding);
}

for (const binding of ['default', 'vim', 'emacs']) {
    test(`writes an event from what is offered, with ${binding} key bindings`, async ({ context, page }) => {
        await useBinding(context, binding);
        await mockBackend(context, { 'a.md': '---\ntags: [work]\n\n---\n\n# A\n', '.mory/calendars.yaml': CALENDARS }, { zone: 'Asia/Tokyo' });
        await page.clock.install({ time: new Date('2026-12-23T05:20:00Z') });
        await openEditor(page, 'a.md');
        await clickLine(page, 2);
        if (binding === 'vim') {
            // Loaded once the editor is made, and until then `i` is a letter like any other.
            await expect(page.locator('.cm-scroller')).toHaveClass(/cm-vimMode/);
            await page.keyboard.press('i');
        }

        await page.keyboard.type('ev');
        await take(page, 'events');
        await expect(offers(page)).toHaveText(['An event at a time', 'A whole day', 'Several days', 'Every week', 'A few dates, listed']);
        await take(page, 'An event at a time');
        await page.keyboard.type('Standup');
        await page.keyboard.press('Tab');
        await page.keyboard.press('Tab');
        await page.keyboard.type('+30m');
        await page.keyboard.press('Enter');
        await page.keyboard.type('cat');
        await take(page, 'category');
        await expect(offers(page)).toHaveText(['meeting', 'holiday']);
        await take(page, 'meeting');
        await page.keyboard.press('Enter');
        // Made for the event's own start, a Wednesday.
        await page.keyboard.type('every other');
        await take(page, 'repeat every other week on Wednesday');
        await page.keyboard.press('Enter');
        await page.keyboard.press('Backspace');
        await page.keyboard.type('exc');
        await take(page, 'exclusions');
        // The rule's own occurrences.
        await expect(offers(page).nth(1)).toHaveText('2027-01-06 15:00:00+09:00');
        await pressOnOffers(page, 'ArrowDown');
        await take(page, '2027-01-06 15:00:00+09:00');
        expect(await beforeCursor(page)).toBe(`---
tags: [work]
events:
  Standup:
    start: 2026-12-23 15:00:00+09:00
    end: +30m
    category: meeting
    repeat:
      freq: weekly
      interval: 2
      byday: [wed]
    exclusions:
      - 2027-01-06 15:00:00+09:00`);
    });
}

test('offers the tags in use, most used first, and none in the text of the note', async ({ context, page }) => {
    await mockBackend(context, {
        'a.md': '---\ntags:\n  - \n---\n\n# A\n\n',
        'b.md': '---\ntags: [work, home]\n---\n# B\n',
        'c.md': '---\ntags: [work, 2026 plans]\n---\n# C\n',
    });
    await openEditor(page, 'a.md');
    await clickLine(page, 2);
    await page.keyboard.press('End');
    await page.keyboard.press('Control+Space');
    await expect(offers(page)).toHaveText(['work', 'home', '2026 plans']);
    await page.keyboard.press('Escape');
    await expect(offers(page)).toHaveCount(0);

    await page.locator('.cm-line').last().click();
    for (const typed of ['<', 'di', '\ntags: ', '\n- wo', '\nevents']) {
        await page.keyboard.type(typed);
        // Longer than a list takes to come up.
        await page.waitForTimeout(300);
        await expect(offers(page)).toHaveCount(0);
    }
    await page.keyboard.press('Control+Space');
    await page.waitForTimeout(300);
    await expect(offers(page)).toHaveCount(0);
});

for (const [binding, keys] of [['default', ['Alt+/', 'Control+Space']], ['vim', ['Alt+/', 'Control+Space']], ['emacs', ['Alt+/']]] as const) {
    test(`lists what can be written at ${keys.join(' and ')}, with ${binding} key bindings`, async ({ context, page }) => {
        await useBinding(context, binding);
        await mockBackend(context, { 'a.md': '---\n\n---\n' });
        await openEditor(page, 'a.md');
        await clickLine(page, 1);
        if (binding === 'vim') {
            await expect(page.locator('.cm-scroller')).toHaveClass(/cm-vimMode/);
            // Outside insert mode, where nothing is typed, nothing is listed. Ctrl+Space moves on there.
            await page.keyboard.press('Alt+/');
            await page.waitForTimeout(300);
            await expect(offers(page)).toHaveCount(0);
            await page.keyboard.press('i');
        }
        for (const key of keys) {
            await expect(async () => {
                await page.keyboard.press(key);
                await expect(offers(page)).toHaveText(['tags', 'events', 'table'], { timeout: 1000 });
            }).toPass();
            await page.keyboard.press('Escape');
            await expect(offers(page)).toHaveCount(0);
            if (binding === 'vim') {
                await page.keyboard.press('i');
            }
        }
        await expect(page.locator('.cm-line')).toHaveText(['---', '', '---', '']);
    });
}

test('lists what can be written at Alt+/ in Vim\'s Replace mode, and writes no slash', async ({ context, page }) => {
    await useBinding(context, 'vim');
    await mockBackend(context, { 'a.md': '---\n\n---\n\n# Plan\n' });
    await openEditor(page, 'a.md');
    await clickLine(page, 4);
    await expect(page.locator('.cm-scroller')).toHaveClass(/cm-vimMode/);
    await page.keyboard.press('0');
    await page.keyboard.press('Shift+R');
    await page.keyboard.press('Alt+/');
    await page.keyboard.type('=');
    await expect(page.locator('.cm-line')).toHaveText(['---', '', '---', '', '= Plan', '']);
    await page.keyboard.press('Escape');
    await clickLine(page, 1);
    await page.keyboard.press('Shift+R');
    await page.keyboard.press('Alt+/');
    await expect(offers(page)).toHaveText(['tags', 'events', 'table']);
    await page.keyboard.type('ta');
    await take(page, 'tags');
    await expect(page.locator('.cm-line').nth(1)).toHaveText(/^tags:/);
});

// The colour of each piece of a line that has one of its own, by what is written there.
async function colours(page: Page, index: number): Promise<Record<string, string>> {
    return await page.locator('.cm-line').nth(index).evaluate((line) => Object.fromEntries(
        [...line.querySelectorAll('span')].map((span) => [span.textContent, window.getComputedStyle(span).color]),
    ));
}

test('colours the frontmatter as YAML and the text after it as Markdown', async ({ context, page }) => {
    await mockBackend(context, { 'a.md': '---\ntask:\n  progress: 40 # of 100\n---\n\n# Heading\n\ntask: *not* a key\n' });
    await openEditor(page, 'a.md');
    const { progress, '40': number, '# of 100': comment } = await colours(page, 2);
    expect(new Set([progress, number, comment, await page.locator('.cm-content').evaluate((content) => window.getComputedStyle(content).color)]).size).toBe(4);
    expect(Object.values(await colours(page, 1))).toEqual([progress]);
    // Which Markdown makes of the lines above a fence.
    const heading = (index: number) => page.locator('.cm-line').nth(index).locator('span').last();
    await expect(heading(5)).toHaveCSS('font-weight', '700');
    await expect(heading(1)).toHaveCSS('font-weight', '400');
    expect(Object.keys(await colours(page, 7))).not.toContain('task');
});

test('comments a line of the frontmatter as YAML', async ({ context, page }) => {
    await mockBackend(context, { 'a.md': '---\ntags: [work]\n---\n\nText\n' });
    await openEditor(page, 'a.md');
    await clickLine(page, 1);
    await page.keyboard.press('Control+/');
    await clickLine(page, 4);
    await page.keyboard.press('Control+/');
    await expect(page.locator('.cm-line')).toHaveText(['---', '# tags: [work]', '---', '', '<!-- Text -->', '']);
});

for (const binding of ['default', 'vim']) {
    test(`goes on with a list at Enter, and ends it at another, with ${binding} key bindings`, async ({ context, page }) => {
        await useBinding(context, binding);
        await mockBackend(context, { 'a.md': '---\ntags:\n  - work\n---\n\n- one\n' });
        await openEditor(page, 'a.md');
        if (binding === 'vim') {
            await expect(page.locator('.cm-scroller')).toHaveClass(/cm-vimMode/);
        }
        for (const [index, typed] of [[2, 'home'], [6, 'two']] as const) {
            await clickLine(page, index);
            await (binding === 'vim' ? page.keyboard.press('Shift+A') : page.keyboard.press('End'));
            await page.keyboard.press('Enter');
            await page.keyboard.type(typed);
            await page.keyboard.press('Escape');
        }
        await expect(page.locator('.cm-line')).toHaveText(['---', 'tags:', '  - work', '  - home', '---', '', '- one', '- two', '']);
        await clickLine(page, 3);
        await (binding === 'vim' ? page.keyboard.press('Shift+A') : page.keyboard.press('End'));
        await page.keyboard.press('Enter');
        await page.keyboard.press('Enter');
        await page.keyboard.type('x-mine: 1');
        await expect(page.locator('.cm-line')).toHaveText(['---', 'tags:', '  - work', '  - home', 'x-mine: 1', '---', '', '- one', '- two', '']);
    });
}

// The note view stays from a note to a file its text links to.
test('reads a YAML file as YAML throughout', async ({ context, page }) => {
    await mockBackend(context, {
        'a.md': '# A\n\n[Settings](/.mory/calendars.yaml)\n',
        '.mory/calendars.yaml': 'categories:\n  meeting: # with others\n    alarms:\n      - -10m\n',
    });
    await openEditor(page, 'a.md');
    await page.getByRole('link', { name: 'Settings' }).click();
    await expect(page.locator('.cm-line').first()).toHaveText('categories:');
    const { meeting: key, '# with others': comment } = await colours(page, 1);
    expect(new Set([key, comment, await page.locator('.cm-content').evaluate((content) => window.getComputedStyle(content).color)]).size).toBe(3);

    await clickLine(page, 3);
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('0m');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('color: green');
    await clickLine(page, 2);
    await page.keyboard.press('Control+/');
    await expect(page.locator('.cm-line')).toHaveText(['categories:', '  meeting: # with others', '    # alarms:', '      - -10m', '      - 0m', '    color: green', '']);
    // What a note's frontmatter may hold is not what this file may.
    await page.keyboard.press('Alt+/');
    await page.waitForTimeout(300);
    await expect(offers(page)).toHaveCount(0);
    await expect(page.locator('.cm-lintRange')).toHaveCount(0);
});

test('leaves Vim\'s insert mode at the first Escape, with something offered or not', async ({ context, page }) => {
    await useBinding(context, 'vim');
    await mockBackend(context, { 'a.md': '---\n\n---\n' });
    await openEditor(page, 'a.md');
    await clickLine(page, 1);
    await expect(page.locator('.cm-scroller')).toHaveClass(/cm-vimMode/);
    await page.keyboard.press('i');
    await page.keyboard.type('ta');
    await expect(offers(page)).toHaveText(['tags', 'table']);
    await page.keyboard.press('Escape');
    await expect(offers(page)).toHaveCount(0);
    await page.keyboard.press('x');
    await expect(page.locator('.cm-line').nth(1)).toHaveText('t');
});

// As in a page still open when a newer version of the app is deployed, which takes the file away.
test('opens a note in the editor where what helps with its frontmatter does not load', async ({ context, page }) => {
    await mockBackend(context, { 'a.md': '---\ntags: [work]\n---\n# A\n' });
    await page.route(/editor-frontmatter/, (route) => route.abort());
    await openEditor(page, 'a.md');
    await clickLine(page, 1);
    await page.keyboard.press('End');
    await page.keyboard.type(' # typed <');
    await expect(page.locator('.cm-line').nth(1)).toHaveText('tags: [work] # typed <');
    await expect(offers(page)).toHaveCount(0);
});

test('offers nothing where a text has no frontmatter to write', async ({ context, page }) => {
    await mockBackend(context, { [`.tasks/${uuid(1)}.md`]: '---\ntask:\n  status:\n    kind: todo\n---\n# T\n\nText\n' });
    await page.goto(`/tasks-next/_/descendants/status?task=${uuid(1)}`);
    await page.locator('.cm-line').last().click();
    await page.keyboard.type('<div');
    await page.keyboard.press('Control+Space');
    await page.waitForTimeout(300);
    await expect(offers(page)).toHaveCount(0);
});

const syntax = (page: Page): Locator => page.locator('.frontmatter-syntax');

async function openSyntax(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Show metadata and contents' }).click();
    await page.getByRole('button', { name: 'Frontmatter syntax' }).click();
    await expect(syntax(page)).toBeVisible();
    // The sidebar slides in over a moment, and the editor is as wide as it leaves.
    await expect.poll(() => page.locator('.sidebar').evaluate((sidebar) => sidebar.getAnimations({ subtree: true }).length)).toBe(0);
}

test('shows how to write the place the cursor is at, and any other looked up there', async ({ context, page }) => {
    // Room for all of the note's lines, so that a click on one scrolls none.
    await page.setViewportSize({ width: 1400, height: 900 });
    await mockBackend(context, { 'weekly.md': NOTE }, { zone: 'Asia/Tokyo' });
    await openEditor(page, 'weekly.md');
    await openSyntax(page);
    const place = page.getByRole('navigation', { name: 'Place in the frontmatter' });
    await expect(place).toHaveText('Frontmatter');

    await page.locator('.cm-line').filter({ hasText: 'start:' }).click();
    await expect(place).toHaveText('Frontmatter › events › Weekly');
    await expect(page.getByRole('region', { name: 'At the cursor' })).toContainText('A rule repeats from here.');

    await syntax(page).getByRole('button', { name: 'repeat' }).click();
    await expect(place).toHaveText('Frontmatter › events › Weekly › repeat');
    await expect(syntax(page).locator('dt').first()).toContainText('freq required');
    await place.getByRole('button', { name: 'Frontmatter' }).click();
    await expect(syntax(page).locator('dt')).toHaveText(['tags', 'events ›', 'table ›']);

    // The cursor is followed again once it goes elsewhere.
    await page.locator('.cm-line').filter({ hasText: 'tags:' }).click();
    await expect(page.getByRole('region', { name: 'At the cursor' })).toContainText('What the note is about');
});

// The language is held by the name the dev server gives it, as in `view-shortcuts.spec.ts`.
test('puts an example asked for before the editor is made in no other note', async ({ context, page }) => {
    const text = '---\ntags: [work]\n---\n\n# Same\n';
    await mockBackend(context, { 'a.md': text, 'b.md': text });
    const { promise, resolve } = Promise.withResolvers<void>();
    let held = false;
    await page.route(/codemirror_lang-markdown/, async (route) => {
        held = true;
        await promise;
        await route.fallback();
    });
    await page.goto('/note/a.md', { waitUntil: 'commit' });
    await expect(page.getByRole('heading', { name: 'Same' })).toBeVisible();
    await page.keyboard.press('e');
    await openSyntax(page);
    test.skip(!held, 'A build names the language otherwise, and the editor is made at once');
    await page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' }).click();
    await page.evaluate(() => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push('/note/b.md');
    });
    await expect(page).toHaveURL(/\/note\/b\.md/);
    // The note opens to be read.
    await expect(page.locator('.cm-content')).toBeHidden();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    resolve();
    await expect(page.locator('.cm-content')).toBeVisible();
    await page.waitForTimeout(300);
    await expect(page.locator('.cm-line')).toHaveText(['---', 'tags: [work]', '---', '', '# Same', '']);
});

test('puts an example asked for before the editor is made in no text an AI Action holds', async ({ context, page }) => {
    await mockBackend(context, {
        '.mory/ai-actions.toml': '[fix]\nname = "Fix"\nprompt = "Fix it"\n',
        'a.md': '---\ntags: [work]\n---\n\n# A\n',
    });
    await page.route(`${API_URL}v2/ai-action`, () => new Promise(() => undefined));
    const { promise, resolve } = Promise.withResolvers<void>();
    let held = false;
    await page.route(/codemirror_lang-markdown/, async (route) => {
        held = true;
        await promise;
        await route.fallback();
    });
    await page.goto('/note/a.md', { waitUntil: 'commit' });
    await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
    await page.keyboard.press('e');
    await openSyntax(page);
    test.skip(!held, 'A build names the language otherwise, and the editor is made at once');
    await page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' }).click();
    await page.getByTitle('AI Actions').click();
    await page.getByRole('listitem').filter({ hasText: /^Fix$/ }).click();
    resolve();
    await expect(page.getByText('The text is locked until the AI Action is done')).toBeVisible();
    await expect(page.locator('.cm-line')).toHaveText(['---', 'tags: [work]', '---', '', '# A', '']);
});

test('names the key that lists what can be written, of the key bindings in use', async ({ context, page }) => {
    await mockBackend(context, { 'a.md': '---\ntags: [work]\n---\n\n# A\n' });
    for (const [settings, said] of [
        [{}, 'Ctrl+Space or Alt+/ in the frontmatter lists what can be written there.'],
        [{ 'editor-keybinding': 'vim' }, 'Ctrl+Space or Alt+/ in the frontmatter lists what can be written there.'],
        [{ 'editor-keybinding': 'emacs' }, 'Alt+/ in the frontmatter lists what can be written there.'],
        [{ 'use-simple-editor': true }, null],
    ] as const) {
        await page.goto('/note/a.md');
        await page.evaluate((values) => {
            for (const key of ['editor-keybinding', 'use-simple-editor']) {
                window.localStorage.removeItem(key);
            }
            Object.entries(values).forEach(([key, value]) => window.localStorage.setItem(key, JSON.stringify(value)));
        }, settings);
        await page.reload();
        await openSyntax(page);
        await expect(syntax(page).getByText('Examples')).toBeVisible();
        const hint = syntax(page).getByText('lists what can be written there');
        await (said === null ? expect(hint).toHaveCount(0) : expect(hint).toHaveText(said));
    }
});

// Beside the list of keys the panes are narrower than the window, and cut off what reaches out.
test('keeps what it offers and says within the panes beside the list of keys', async ({ context, page }) => {
    await page.setViewportSize({ width: 980, height: 700 });
    await mockBackend(context, { 'a.md': '---\nevents:\n  Standup:\n    start: 2026-12-23\n    \n    category: meetign\n---\n# A\n' });
    await openEditor(page, 'a.md');
    await openSyntax(page);
    const panes = (await page.locator('.editable-viewer').boundingBox())!;
    const expectWithin = async (tooltip: Locator) => {
        await expect(tooltip).toBeVisible();
        await expect.poll(async () => {
            const box = (await tooltip.boundingBox())!;
            return box.x >= panes.x && box.x + box.width <= panes.x + panes.width;
        }).toBe(true);
    };
    await clickLine(page, 4);
    await page.keyboard.press('End');
    await page.keyboard.press('Control+Space');
    await expectWithin(page.locator('.cm-tooltip-autocomplete > ul'));
    await page.keyboard.press('Escape');

    await page.locator('.cm-lintRange-error').hover();
    await expectWithin(page.locator('.cm-tooltip-lint'));
});

for (const binding of ['default', 'vim']) {
    test(`puts an example in the note, to be typed over, with ${binding} key bindings`, async ({ context, page }) => {
        await useBinding(context, binding);
        await mockBackend(context, { 'a.md': '# A\n' }, { zone: 'Asia/Tokyo' });
        await page.clock.install({ time: new Date('2026-12-23T05:20:00Z') });
        // From the viewer alone, which makes way for the editor.
        await page.goto('/note/a.md');
        await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
        await openSyntax(page);
        await page.getByRole('region', { name: 'Every week' }).getByRole('button', { name: 'Insert' }).click();
        await expect(page.locator('.cm-content')).toBeFocused();
        await expect(page.locator('.cm-content')).toContainText('New event:');
        await page.keyboard.type('Standup');
        await expect(page.locator('.cm-line')).toHaveText([
            '---',
            'events:',
            '  Standup:',
            '    start: 2026-12-23 15:00:00+09:00',
            '    end: +1h',
            '    repeat:',
            '      freq: weekly',
            '      byday: [wed]',
            '---',
            '',
            '# A',
            '',
        ]);
        // The cursor is at the event's name, whose rule is there already once it is in the event.
        await page.locator('.cm-line').filter({ hasText: 'end:' }).click();
        await expect(page.getByRole('region', { name: 'Every day' }).getByRole('button', { name: 'Insert' })).toBeDisabled();
        await page.getByRole('region', { name: 'One occurrence left out' }).getByRole('button', { name: 'Insert' }).click();
        await expect(page.locator('.cm-line').nth(9)).toHaveText('      - 2026-12-23 15:00:00+09:00');
        await expect(page.locator('.cm-lintRange')).toHaveCount(0);
    });
}

// The editor is made once what helps with the frontmatter is loaded, and the example asked for before.
for (const binding of ['default', 'vim']) {
    test(`puts an example in the note once its editor is made, with ${binding} key bindings`, async ({ context, page }) => {
        await useBinding(context, binding);
        await mockBackend(context, { 'a.md': '# A\n' });
        const { promise, resolve: release } = Promise.withResolvers<void>();
        await page.route(/editor-frontmatter/, async (route) => {
            await promise;
            await route.fallback();
        });
        // Firefox counts the page as loading for as long.
        await page.goto('/note/a.md', { waitUntil: 'commit' });
        await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
        await openSyntax(page);
        const insert = page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' });
        await insert.click();
        await expect(page.getByRole('button', { name: 'Editor and viewer', exact: true })).toHaveClass(/v-btn--active/);
        await expect(page.locator('.cm-content')).toHaveCount(0);
        // As a reader does who saw nothing come of it.
        await insert.click();
        release();
        await expect(page.locator('.cm-content')).toBeFocused();
        await expect(page.locator('.cm-content')).toContainText('New event:');
        await page.keyboard.type('Holiday');
        await expect(page.locator('.cm-line').nth(2)).toHaveText('  Holiday:');
        await expect(page.locator('.cm-line').filter({ hasText: 'events:' })).toHaveCount(1);
    });
}

test('puts an example in the note in the simple editor', async ({ context, page }) => {
    await context.addInitScript(() => {
        window.localStorage.setItem('use-simple-editor', 'true');
    });
    await mockBackend(context, { 'a.md': '---\ntags: [work]\n---\n# A\n' });
    await page.goto('/note/a.md');
    await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await openSyntax(page);
    await expect(page.getByRole('region', { name: 'Tags' }).getByRole('button', { name: 'Insert' })).toBeDisabled();
    await page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' }).click();
    await page.keyboard.type('Holiday');
    await expect(page.locator('textarea.simple-editor')).toHaveValue(/^---\ntags: \[work\]\nevents:\n {2}Holiday:\n {4}start: \d{4}-\d{2}-\d{2}\n---\n# A\n$/);
    await expect(page.getByRole('region', { name: 'At the cursor' })).toHaveCount(0);
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('region', { name: 'At the cursor' })).toContainText('start');
});

test('follows the simple editor from one note to the next', async ({ context, page }) => {
    await context.addInitScript(() => {
        window.localStorage.setItem('use-simple-editor', 'true');
    });
    await mockBackend(context, {
        'a.md': '---\nevents:\n  Standup:\n    start: 2026-12-23\n---\n# A\n',
        'b.md': '---\nevents:\n  Holiday:\n    start: 2026-12-23\n---\n# B\n',
    });
    await page.goto('/note/a.md');
    await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await openSyntax(page);
    const place = page.getByRole('navigation', { name: 'Place in the frontmatter' });
    await page.locator('textarea.simple-editor').press('ControlOrMeta+Home');
    for (let line = 0; line < 3; line += 1) {
        await page.keyboard.press('ArrowDown');
    }
    await page.keyboard.press('End');
    await expect(place).toHaveText('Frontmatter › events › Standup');

    await page.locator('a[href="/note/b.md"]').click();
    await expect(page.getByRole('heading', { name: 'B', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    // At the end of the text, where a textarea puts its cursor.
    await expect(page.locator('textarea.simple-editor')).toBeVisible();
    await expect(place).toHaveText('Frontmatter');
});

test('shows the example put in a long note in the simple editor', async ({ context, page }) => {
    await context.addInitScript(() => {
        window.localStorage.setItem('use-simple-editor', 'true');
    });
    await mockBackend(context, { 'a.md': `# A\n${'\nText\n'.repeat(200)}` });
    await page.goto('/note/a.md');
    await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await openSyntax(page);
    const editor = page.locator('textarea.simple-editor');
    await editor.evaluate((element) => {
        element.scrollTop = 2000;
    });
    await page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' }).click();
    await expect(editor).toBeFocused();
    await expect(editor).toHaveValue(/^---\nevents:\n {2}New event:\n/);
    await expect.poll(() => editor.evaluate((element) => element.scrollTop)).toBeLessThan(100);
});

test('gives way to the note on a phone once an example is put in', async ({ context, page }) => {
    await page.setViewportSize({ width: 390, height: 800 });
    await mockBackend(context, { 'a.md': '# A\n' });
    await page.goto('/note/a.md');
    await expect(page.getByRole('heading', { name: 'A', exact: true })).toBeVisible();
    await openSyntax(page);
    await page.getByRole('region', { name: 'A whole day' }).getByRole('button', { name: 'Insert' }).click();
    await expect(page.locator('.cm-content')).toBeVisible();
    await expect(syntax(page)).not.toBeInViewport();
    await expect(page.locator('.cm-content')).toContainText('New event:');
});
