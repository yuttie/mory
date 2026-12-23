import { expect, test } from '@playwright/test';
import type { BrowserContext, Page } from '@playwright/test';
import { mockBackend } from './backend';

const PIXEL = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
    'base64',
);
test.skip(({ browserName }) => browserName === 'firefox', 'Firefox does not route what the service worker asks for, which fetches the media');

const FILES = { 'first.pdf': 'the first', 'second.pdf': 'the second', 'photo.png': '' };

// A move within the app, as a link in a note or Back makes, for which the view stays.
async function push(page: Page, path: string): Promise<void> {
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, path);
}

async function serve(context: BrowserContext, held?: { path: string; asked: () => void; until: Promise<void> }): Promise<void> {
    await context.route(/\/api\/(v2\/)?files\/[^/]+\.(pdf|png)$/, async (route) => {
        const path = new URL(route.request().url()).pathname.split('/').pop() as keyof typeof FILES;
        if (path === held?.path) {
            held.asked();
            await held.until;
        }
        await route.fulfill(path.endsWith('.png')
            ? { body: PIXEL, contentType: 'image/png' }
            : { body: FILES[path], contentType: 'application/pdf' });
    });
}

// What the PDF shown is of, whatever name stands under it.
function shownPdf(page: Page): Promise<string | null> {
    return page.evaluate(async () => {
        const url = document.querySelector('.pdf-viewer object')?.getAttribute('data');
        return url?.startsWith('blob:') ? (await fetch(url)).text() : null;
    });
}

test('shows the file moved to rather than the one before', async ({ context, page }) => {
    await mockBackend(context, FILES);
    await serve(context);
    await page.goto('/media/first.pdf');
    await expect.poll(() => shownPdf(page)).toBe('the first');
    await expect(page).toHaveTitle(/^first\.pdf /);

    await push(page, '/media/second.pdf');
    await expect(page).toHaveTitle(/^second\.pdf /);
    await expect.poll(() => shownPdf(page)).toBe('the second');
    await expect(page.locator('.media-info')).toContainText('second.pdf');

    await push(page, '/media/gone.pdf');
    await expect(page.getByRole('heading', { name: 'File Not Found' })).toBeVisible();
    await expect(page).toHaveTitle(/^gone\.pdf /);

    await push(page, '/media/first.pdf');
    await expect.poll(() => shownPdf(page)).toBe('the first');
    await expect(page.getByRole('heading', { name: 'File Not Found' })).toHaveCount(0);
});

test('shows an image after a PDF, and a PDF after an image', async ({ context, page }) => {
    await mockBackend(context, FILES);
    await serve(context);
    await page.goto('/media/first.pdf');
    await expect.poll(() => shownPdf(page)).toBe('the first');
    await push(page, '/media/photo.png');
    await expect(page.locator('.image-viewer img')).toHaveAttribute('src', /\/photo\.png$/);
    await push(page, '/media/second.pdf');
    await expect.poll(() => shownPdf(page)).toBe('the second');
});

test('drops the file left where it comes after the one moved to', async ({ context, page }) => {
    await mockBackend(context, FILES);
    let answer = (): void => {};
    const until = new Promise<void>((resolve) => {
        answer = resolve;
    });
    // From within the route, as the page's own events tell nothing of what its worker asks for.
    const asked = new Promise<void>((resolve) => {
        void serve(context, { path: 'first.pdf', asked: resolve, until });
    });
    await page.goto('/media/first.pdf');
    await asked;
    await push(page, '/media/second.pdf');
    await expect.poll(() => shownPdf(page)).toBe('the second');
    answer();
    await page.waitForTimeout(500);
    expect(await shownPdf(page)).toBe('the second');
    await expect(page).toHaveTitle(/^second\.pdf /);
});
