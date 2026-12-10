import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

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
    const field = page.getByLabel('New path');
    await field.fill(ODD_PATH);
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
});
