import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

// A path with the characters that end a URL's path early when they are not encoded: a fragment, a
// query and a percent sign.
const ODD_PATH = 'notes/name#draft?100%.md';

// Where the page is, with its path decoded. The fragment and the query are compared as well, so a
// URL that moved part of the path into either of them fails too.
function pageLocation(page: Page): { path: string; search: string; hash: string } {
    const url = new URL(page.url());
    return {
        path: decodeURIComponent(url.pathname),
        search: url.search,
        hash: url.hash,
    };
}

test('links an event error to the note it is defined in, whatever its name', async ({ context, page }) => {
    await mockBackend(context, {
        [ODD_PATH]: [
            '---',
            'events:',
            '  Broken:',
            '    start: not a date',
            '---',
            '',
            '# Odd name',
            '',
        ].join('\n'),
    });
    await page.goto('/calendar');

    const link = page.getByRole('alert').getByRole('link', { name: 'Odd name' });
    await link.click();

    await expect.poll(() => pageLocation(page)).toEqual({ path: `/note/${ODD_PATH}`, search: '', hash: '' });
});

test('redirects to the path a note is renamed to, whatever its name', async ({ context, page }) => {
    await mockBackend(context, { 'notes/old.md': '# Old\n' });
    await page.goto('/note/notes/old.md');

    await page.getByRole('button', { name: 'Rename' }).click();
    const field = page.getByLabel('New name');
    await field.fill(ODD_PATH.slice('notes/'.length));
    await page.getByRole('dialog').getByRole('button', { name: 'Rename' }).click();

    await expect.poll(() => pageLocation(page)).toEqual({ path: `/note/${ODD_PATH}`, search: '', hash: '' });
});

// A note names the file it links rather than the app's page for it, and the link leads to that page
// wherever the app is served.
test.describe('a link in a note', () => {
    const NOTES = {
        'linux/notifications.md': [
            '# Notifications',
            '',
            'See [D-Bus](/linux/d-bus.md), [the kernel](kernel.md#h-zen), [the index](../index.md)',
            'and [a photo](/photos/desk.png).',
            '',
            '![a diagram](diagram.png) <img src="/photos/desk.png" alt="the desk">',
            '',
        ].join('\n'),
        'linux/diagram.png': 'not really a picture',
        'linux/d-bus.md': '# D-Bus\n',
        'linux/kernel.md': '# Kernel\n\n## Zen\n',
        'index.md': '# Index\n',
        'photos/desk.png': 'not really a picture',
    };

    function today(): { year: number; month: string; day: string; date: string } {
        const now = new Date();
        const year = now.getFullYear();
        const month = String(now.getMonth() + 1).padStart(2, '0');
        const day = String(now.getDate()).padStart(2, '0');
        return { year, month, day, date: `${year}-${month}-${day}` };
    }

    function link(page: Page, name: string) {
        return page.locator('.viewer-pane').getByRole('link', { name });
    }

    test('names the page that shows the file, from the root or from the note', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/note/linux/notifications.md');

        await expect(link(page, 'D-Bus')).toHaveAttribute('href', '/note/linux/d-bus.md');
        await expect(link(page, 'the kernel')).toHaveAttribute('href', '/note/linux/kernel.md#h-zen');
        await expect(link(page, 'the index')).toHaveAttribute('href', '/note/index.md');
        await expect(link(page, 'a photo')).toHaveAttribute('href', '/media/photos/desk.png');
    });

    test('loads an image from the root or from the note', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/note/linux/notifications.md');

        const viewer = page.locator('.viewer-pane');
        await expect(viewer.getByRole('img', { name: 'a diagram' })).toHaveAttribute('src', `${API_URL}files/linux/diagram.png`);
        await expect(viewer.getByRole('img', { name: 'the desk' })).toHaveAttribute('src', `${API_URL}files/photos/desk.png`);
    });

    test('opens the note within the app', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await page.goto('/note/linux/notifications.md');
        await expect(link(page, 'D-Bus')).toBeVisible();
        // Gone if the page is loaded again.
        await page.evaluate(() => {
            (window as unknown as { loadedOnce: boolean }).loadedOnce = true;
        });

        await link(page, 'D-Bus').click();

        await expect.poll(() => pageLocation(page)).toEqual({ path: '/note/linux/d-bus.md', search: '', hash: '' });
        await expect(page.locator('.viewer-pane').getByRole('heading', { name: 'D-Bus' })).toBeVisible();
        expect(await page.evaluate(() => (window as unknown as { loadedOnce?: boolean }).loadedOnce)).toBe(true);
    });

    // A `#`, a `?` and a `%` in a name are written encoded, as a space is: as written, each ends the
    // path or the link.
    test('names a file whatever its name', async ({ context, page }) => {
        await mockBackend(context, {
            'linux/notifications.md': '# Notifications\n\n[Odd](/notes/name%23draft%3F100%25.md) ![a photo](<my photo.png>)\n',
            'linux/my photo.png': 'not really a picture',
            [ODD_PATH]: '# Odd name\n',
        });
        await page.goto('/note/linux/notifications.md');

        const viewer = page.locator('.viewer-pane');
        await expect(viewer.getByRole('img', { name: 'a photo' })).toHaveAttribute('src', `${API_URL}files/linux/my%20photo.png`);
        await link(page, 'Odd').click();

        await expect.poll(() => pageLocation(page)).toEqual({ path: `/note/${ODD_PATH}`, search: '', hash: '' });
        await expect(viewer.getByRole('heading', { name: 'Odd name' })).toBeVisible();
    });

    // A note opened by its address is drawn before the listing arrives, and only the listing says
    // which view shows a file.
    test('leads to the view that shows the file once the listing says which', async ({ context, page }) => {
        await mockBackend(context, NOTES);
        let list = () => {};
        const listed = new Promise<void>((resolve) => {
            list = resolve;
        });
        await page.route(`${API_URL}v2/entries**`, async (route) => {
            await listed;
            await route.fallback();
        });
        await page.goto('/note/linux/notifications.md');
        // Taken for a note until then, as a file yet to be written is.
        await expect(link(page, 'a photo')).toHaveAttribute('href', '/note/photos/desk.png');

        list();

        await expect(link(page, 'a photo')).toHaveAttribute('href', '/media/photos/desk.png');
        await expect(link(page, 'D-Bus')).toHaveAttribute('href', '/note/linux/d-bus.md');
    });

    // A render the listing's arrival replaces may still be waiting for a grammar to load, at its last
    // chunk. What it then made has the links of before the listing, and the render that replaced it
    // would take that for its own of every chunk it had yet to reach.
    test('leads to the view that shows the file from a note still being drawn as the listing arrives', async ({ context, page }) => {
        const sections = Array.from({ length: 20 }, (_, index) => `## Section ${index}\n\nText.\n`);
        await mockBackend(context, {
            'linux/notifications.md': [
                '# Notifications',
                '',
                '[An early photo](/photos/desk.png)',
                '',
                ...sections,
                '## Photos',
                '',
                '[A late photo](/photos/desk.png)',
                '',
                '## Code',
                '',
                '```rust',
                'fn main() {}',
                '```',
                '',
            ].join('\n'),
            'photos/desk.png': 'not really a picture',
        });
        let list = () => {};
        const listed = new Promise<void>((resolve) => {
            list = resolve;
        });
        let load = () => {};
        const loaded = new Promise<void>((resolve) => {
            load = resolve;
        });
        await page.route(`${API_URL}v2/entries**`, async (route) => {
            await listed;
            await route.fallback();
        });
        // The grammar, as the dev server serves it and as a build names its chunk.
        await page.route(/\/rust(-[\w-]+)?\.js(\?.*)?$/, async (route) => {
            await loaded;
            await route.fallback();
        });
        await page.goto('/note/linux/notifications.md');
        // Drawn down to the last chunk, which waits for its grammar.
        await expect(link(page, 'A late photo')).toHaveAttribute('href', '/note/photos/desk.png');

        list();
        // The render that replaces it has started, and has the sections between yet to draw.
        await expect(link(page, 'An early photo')).toHaveAttribute('href', '/media/photos/desk.png');
        load();

        await expect(page.locator('.viewer-pane .hljs-keyword').first()).toBeVisible();
        await expect(link(page, 'A late photo')).toHaveAttribute('href', '/media/photos/desk.png');
    });

    test('leaves a click that asks for another tab, and a link to another site, to the browser', async ({ context, page }) => {
        await mockBackend(context, {
            ...NOTES,
            // To a path the app has a page for, on a site that is not the app.
            'linux/away.md': '# Away\n\n[D-Bus](d-bus.md) and [elsewhere](https://example.com/note/linux/d-bus.md).\n',
        });
        await context.route('https://example.com/**', (route) => route.fulfill({
            contentType: 'text/html',
            body: '<title>Elsewhere</title>',
        }));
        await page.goto('/note/linux/away.md');

        const opened = context.waitForEvent('page');
        await link(page, 'D-Bus').click({ modifiers: ['ControlOrMeta'] });
        const tab = await opened;
        await expect.poll(() => pageLocation(tab)).toEqual({ path: '/note/linux/d-bus.md', search: '', hash: '' });
        expect(pageLocation(page)).toEqual({ path: '/note/linux/away.md', search: '', hash: '' });

        await link(page, 'elsewhere').click();
        await expect(page).toHaveTitle('Elsewhere');
    });

    // Neither is at the note's address, which is what the browser would read a link from.
    test('is read from the note in the calendar and from the task in its editor', async ({ context, page }) => {
        const { year, month, day, date } = today();
        const task = uuid(1);
        await mockBackend(context, {
            'meetings/standup.md': [
                '---',
                'events:',
                '  Standup:',
                `    start: ${date}`,
                '    note: "[Minutes](minutes.md), [the index](/index.md) and ![a board](board.png)"',
                '---',
                '',
                '# Standup',
                '',
            ].join('\n'),
            'meetings/minutes.md': '# Minutes\n',
            'meetings/board.png': 'not really a picture',
            'index.md': '# Index\n',
            [`.tasks/${task}.md`]: [
                '---',
                'task:',
                '  status:',
                '    kind: todo',
                '---',
                '',
                '# Errand',
                '',
                `[A list](${task}/list.md), [the index](/index.md) and ![a map](map.png)`,
                '',
            ].join('\n'),
        });

        await page.goto(`/calendar/month/${year}/${month}/${day}`);
        await page.getByText('Standup').first().click();
        const card = page.locator('.event-card');
        await expect(card.getByRole('link', { name: 'the index' })).toHaveAttribute('href', '/note/index.md');
        await expect(card.getByRole('img', { name: 'a board' })).toHaveAttribute('src', `${API_URL}files/meetings/board.png`);
        await expect(card.getByRole('link', { name: 'Minutes' })).toHaveAttribute('href', '/note/meetings/minutes.md');
        await page.evaluate(() => {
            (window as unknown as { loadedOnce: boolean }).loadedOnce = true;
        });
        await card.getByRole('link', { name: 'Minutes' }).click();
        await expect(page.locator('.viewer-pane').getByRole('heading', { name: 'Minutes' })).toBeVisible();
        expect(await page.evaluate(() => (window as unknown as { loadedOnce?: boolean }).loadedOnce)).toBe(true);

        await page.goto(`/tasks-next/_/descendants/status?task=${task}`);
        const editor = page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') }).locator('.viewer-pane');
        await expect(editor.getByRole('link', { name: 'A list' })).toHaveAttribute('href', `/note/.tasks/${task}/list.md`);
        await expect(editor.getByRole('link', { name: 'the index' })).toHaveAttribute('href', '/note/index.md');
        await expect(editor.getByRole('img', { name: 'a map' })).toHaveAttribute('src', `${API_URL}files/.tasks/map.png`);
    });

    // A feed's description is someone else's text, which names no file of this repository.
    test('is left as written in what a subscribed calendar says', async ({ context, page }) => {
        const { year, month, day, date } = today();
        await mockBackend(context, { 'agenda.md': '# Agenda\n' });
        await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
            calendars: [{ id: 'work', name: 'Work', error: null }],
            events: [{
                calendar: 'work',
                uid: 'review@example.com',
                recurrence_id: date,
                name: 'Review',
                start: date,
                note: '[The agenda](/agenda.md) and ![a logo](/logo.png)',
            }],
            series: { 'review@example.com': { name: 'Review', start: date } },
            truncated: false,
        } }));

        await page.goto(`/calendar/month/${year}/${month}/${day}`);
        await page.getByText('Review').first().click();

        const card = page.locator('.event-card');
        await expect(card.getByRole('link', { name: 'The agenda' })).toHaveAttribute('href', '/agenda.md');
        await expect(card.getByRole('img', { name: 'a logo' })).toHaveAttribute('src', '/logo.png');
    });
});
