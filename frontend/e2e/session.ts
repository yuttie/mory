import { expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { API_URL } from './backend';

// Ends the session: moried refuses whatever is asked of it from here on, until the reader logs in.
export async function expireSession(page: Page): Promise<void> {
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
