import { expect, test } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

const NOTES = { 'note.md': '# Note\n\nText.\n' };

// What `mockBackend` has no answer of its own to.
const STATUS = { commit: '', head: '', lexical: { state: 'ready', indexed_commit: '' }, semantic: { state: 'disabled' } };
const FOUND_NOTHING = { ...STATUS, requested_mode: 'text', executed_modes: ['text'], warnings: [], hits: [] };

// What each view waits for as it opens.
const VIEWS = [
    { name: 'Home', address: '/', awaited: 'v2/entries**' },
    { name: 'Files', address: '/files', awaited: 'v2/entries**' },
    { name: 'Note', address: '/note/note.md', awaited: 'v2/files/note.md**' },
    { name: 'Search', address: '/search?q=text&mode=text', awaited: 'v2/search' },
];

// The app bar and the drawer stay usable while a view loads, so what they open has to come out above
// them, and stay there once the view has loaded.
for (const { name, address, awaited } of VIEWS) {
    test(`opens a menu above the drawer while ${name} loads`, async ({ context, page }) => {
        await mockBackend(context, NOTES);
        await context.route(`${API_URL}v2/search/status`, (route) => route.fulfill({ json: STATUS }));
        await context.route(`${API_URL}v2/search`, (route) => route.fulfill({ json: FOUND_NOTHING }));
        let release = () => {};
        const released = new Promise<void>((resolve) => {
            release = resolve;
        });
        await page.route(`${API_URL}${awaited}`, async (route) => {
            await released;
            await route.fallback();
        });
        await page.goto(address);
        const loading = page.locator('.v-progress-circular[role="progressbar"]');
        await expect(loading).toBeVisible();

        await page.locator('.account-item').click();
        const config = page.locator('.v-menu').getByText('Config', { exact: true });
        await config.click({ trial: true });
        release();
        await expect(loading).toBeHidden();
        await config.click();
        await expect(page.getByRole('dialog').filter({ hasText: 'Config' })).toBeVisible();
    });
}
