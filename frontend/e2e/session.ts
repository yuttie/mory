import { expect } from '@playwright/test';
import type { Page, Request } from '@playwright/test';
import { API_URL } from './backend';

// Waits until the page has asked nothing of moried for half a second. `networkidle` says only that it
// was idle once since it was loaded, and is no wait at all from then on, though the page may be reading
// still: for what opened it, or for a dialog the test has opened since.
async function settle(page: Page): Promise<void> {
    let last = Date.now();
    const seen = (request: Request): void => {
        if (request.url().startsWith(API_URL)) {
            last = Date.now();
        }
    };
    page.on('request', seen);
    page.on('requestfinished', seen);
    await expect.poll(() => Date.now() - last, { intervals: [50] }).toBeGreaterThan(500);
    page.off('request', seen);
    page.off('requestfinished', seen);
}

// Ends the session: moried refuses whatever is asked of it from here on, until the reader logs in.
// Once what the page was reading has come: refused, that would ask for the login before the reader
// has done what a test is of.
export async function expireSession(page: Page): Promise<void> {
    await settle(page);
    let expired = true;
    await page.route(`${API_URL}**`, async (route) => {
        if (route.request().url() === `${API_URL}login`) {
            expired = false;
        }
        if (expired) {
            await route.fulfill({ status: 401, body: '' });
            return;
        }
        await route.fallback();
    });
}

// As a reader does, by a click in the field: a dialog left open under the login must neither lie over
// it nor take the focus back.
export async function logIn(page: Page): Promise<void> {
    const username = page.getByRole('textbox', { name: 'Username' });
    await expect(username).toBeFocused();
    await username.click();
    await page.keyboard.type('test');
    await page.keyboard.press('Tab');
    await page.keyboard.type('password');
    await expect(page.getByLabel('Password')).toHaveValue('password');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { name: 'Login' })).toBeHidden();
}
