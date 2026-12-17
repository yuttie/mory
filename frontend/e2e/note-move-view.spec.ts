import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

// The Note view's side of a move: where it goes once the note is moved, and what it offers while
// the move is under way.

const NOTES = {
    'projects.md': '# Projects\n',
    'projects/plan.md': '# Plan\n',
    'projects/plan/step.md': '# Step\n',
    'ideas.md': '# Ideas\n',
};

// Holds the move until the function it resolves to is called.
async function holdMove(page: Page): Promise<() => void> {
    let release = (): void => undefined;
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/note-moves`, async (route) => {
        // Not the dialog asking what a move would do, which moves nothing.
        if (route.request().postDataJSON().dry_run !== true) {
            await released;
        }
        await route.fallback();
    });
    return release;
}

async function moveUnder(page: Page, title: string): Promise<void> {
    await page.getByRole('button', { name: 'Move', exact: true }).click();
    const dialog = page.getByRole('dialog').filter({ hasText: 'Move Note' });
    await dialog.getByRole('listbox', { name: 'Places' }).getByText(title, { exact: true }).click();
    await dialog.getByRole('button', { name: 'Move Here' }).click();
}

function isDisabled(button: Locator): Promise<void> {
    // A disabled `v-icon-btn` says so by its class alone.
    return expect(button).toHaveClass(/v-icon-btn--disabled/);
}

test('stays on the note the reader went on to before the note was renamed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await holdMove(page);
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
    await moveUnder(page, 'Ideas');

    await page.getByRole('navigation', { name: 'Note breadcrumbs' }).getByRole('link', { name: 'Projects' }).click();
    await expect(page).toHaveURL(/\/note\/projects\.md$/);
    await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
    release();

    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
    ]);
    // Taken to the moved note, the view would have shown the text of this one at its address.
    await expect(page).toHaveURL(/\/note\/projects\.md$/);
    await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
});

test('stays on the page the reader left the note for before it was renamed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await holdMove(page);
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
    await moveUnder(page, 'Ideas');

    await page.getByRole('link', { name: 'Calendar' }).click();
    await expect(page).toHaveURL(/\/calendar(\/|$)/);
    release();

    await expect.poll(() => repository.renames.length).toBe(2);
    await expect(page).toHaveURL(/\/calendar(\/|$)/);
});

test('offers no other move or rename while a move is under way', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await holdMove(page);
    await page.goto('/note/projects/plan.md');
    await moveUnder(page, 'Ideas');

    // A second move asked for now would be worked out from where the files were before the first.
    await isDisabled(page.getByRole('button', { name: 'Move', exact: true }));
    await isDisabled(page.getByRole('button', { name: 'Rename' }));
    release();

    await expect(page).toHaveURL(/\/note\/ideas\/plan\.md$/);
    await expect(page.getByRole('button', { name: 'Move', exact: true })).not.toHaveClass(/v-icon-btn--disabled/);
    await expect(page.getByRole('button', { name: 'Rename' })).not.toHaveClass(/v-icon-btn--disabled/);
    expect(repository.moves).toHaveLength(1);
});

// A rename gives the note another name where it stands, and the notes under it the name with it,
// in the one change, so they stay under it.
test('renames a note where it stands, with the notes under it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await page.getByRole('button', { name: 'Rename' }).click();
    const field = page.getByLabel('New name');
    await field.fill('scheme.md');
    await expect(page.getByRole('dialog').getByRole('button', { name: 'Rename' })).toBeEnabled();
    await field.press('Enter');

    await expect(page).toHaveURL(/\/note\/projects\/scheme\.md$/);
    expect(repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'projects/scheme.md' },
        { from: 'projects/plan/step.md', to: 'projects/scheme/step.md' },
    ]);
    await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
    await expect(page.getByRole('navigation', { name: 'Note breadcrumbs' }).getByRole('link', { name: 'Projects' })).toBeVisible();
});

test('moves the note and the files under it as one change', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await moveUnder(page, 'Ideas');

    await expect(page).toHaveURL(/\/note\/ideas\/plan\.md$/);
    expect(repository.moves).toEqual([[
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
    ]]);
});

test('moves nothing where the move is refused', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    // Only once asked to move: asked what the move would do, moried saw nothing in its way yet.
    await page.route(`${API_URL}v2/note-moves`, async (route) => {
        await (route.request().postDataJSON().dry_run === true
            ? route.fallback()
            : route.fulfill({ status: 409, body: 'ideas/plan/step.md already exists', contentType: 'text/plain' }));
    });
    await page.goto('/note/projects/plan.md');
    await moveUnder(page, 'Ideas');

    await expect(page.getByText('ideas/plan/step.md already exists')).toBeVisible();
    await expect(page).toHaveURL(/\/note\/projects\/plan\.md$/);
    expect(repository.renames).toEqual([]);
});
