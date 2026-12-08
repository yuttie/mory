import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

// An event's popup has to be closed with what a thumb can reach. On a phone a menu as wide as the
// popup covers nearly all of the screen and leaves next to nothing outside it to tap.

function today(): { year: number; month: string; day: string; date: string } {
    const now = new Date();
    const year = now.getFullYear();
    const month = String(now.getMonth() + 1).padStart(2, '0');
    const day = String(now.getDate()).padStart(2, '0');
    return { year, month, day, date: `${year}-${month}-${day}` };
}

// A note long enough that the popup cannot show all of it at once.
const NOTE = Array.from({ length: 60 }, (_, index) => `Item ${index + 1}`).join('\n\n');

async function openPopup(context: BrowserContext, page: Page): Promise<void> {
    await mockBackend(context, {});
    const { year, month, day, date } = today();
    await context.route(`${API_URL}v2/imported-events**`, (route) => route.fulfill({ json: {
        calendars: [{ id: 'work', name: 'Work', error: null }],
        events: [{
            calendar: 'work',
            uid: 'review@example.com',
            recurrence_id: date,
            name: 'Review',
            start: date,
            note: NOTE,
        }],
        series: { 'review@example.com': { name: 'Review', start: date } },
        truncated: false,
    } }));
    await page.goto(`/calendar/month/${year}/${month}/${day}`);
    await page.getByText('Review').first().click();
    await expect(page.locator('.event-card')).toBeVisible();
}

test('the popup of an event closes by its own button', async ({ context, page }) => {
    await openPopup(context, page);
    await expect(page.locator('.v-menu .event-card')).toBeVisible();
    await page.locator('.event-card').getByRole('button', { name: 'Close' }).click();
    await expect(page.locator('.event-card')).toBeHidden();
});

test.describe('on a phone', () => {
    test.use({ viewport: { width: 360, height: 640 } });

    test('the popup of an event is a sheet along the bottom edge', async ({ context, page }) => {
        await openPopup(context, page);
        const card = page.locator('.v-bottom-sheet .event-card');
        await expect(card).toBeVisible();
        // A modal dialog, named for a screen reader as the event is.
        await expect(page.getByRole('dialog', { name: 'Review' })).toBeVisible();
        // Once the sheet has risen: its bottom edge is the screen's.
        await expect.poll(async () => {
            const box = await card.boundingBox();
            return box === null ? 0 : Math.round(box.y + box.height);
        }).toBe(640);
        const box = (await card.boundingBox())!;
        expect(box.width).toBe(360);
        // Its top stops short of the screen's, to say what the sheet is over. With a note this long,
        // that leaves the app bar alone in sight: the sheet covers the whole of the calendar.
        expect(box.y).toBeGreaterThan(0);
    });
});

// A menu and a sheet each scroll a card too long for them whole, toolbar and all, unless the card
// scrolls its note alone.
for (const { popup, viewport } of [
    { popup: '.v-menu', viewport: { width: 1280, height: 720 } },
    { popup: '.v-bottom-sheet', viewport: { width: 360, height: 640 } },
]) {
    test.describe(`${viewport.width}px wide`, () => {
        test.use({ viewport });

        test('the button closing the popup stays in sight while a long note scrolls', async ({ context, page }) => {
            await openPopup(context, page);
            const card = page.locator(`${popup} .event-card`);
            await card.getByText('Item 60').scrollIntoViewIfNeeded();
            await expect(card.getByText('Item 60')).toBeInViewport();
            const close = card.getByRole('button', { name: 'Close' });
            await expect(close).toBeInViewport();
            await close.click();
            await expect(card).toBeHidden();
        });
    });
}
