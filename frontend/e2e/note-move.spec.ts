import { expect, test } from '@playwright/test';
import type { BrowserContext, Locator, Page } from '@playwright/test';
import { API_URL, mockBackend } from './backend';

const NOTES = {
    'projects.md': '# Projects\n',
    'projects/plan.md': '# Plan\n',
    'projects/plan/step.md': '# Step\n',
    'projects/plan/figure.png': '',
    'ideas.md': '# Ideas\n',
    'archive.md': '# Archive\n',
    'archive/ideas.md': '# Old ideas\n',
    '.mory/tasks.yaml': '{}\n',
};

function dialog(page: Page): Locator {
    return page.getByRole('dialog').filter({ hasText: 'Move Note' });
}

function parents(page: Page): Locator {
    return dialog(page).getByRole('list', { name: 'Parent notes' });
}

// What the button beside it moves the note under.
function chosen(page: Page): Locator {
    return dialog(page).locator('.chosen-parent');
}

function moveHere(page: Page): Locator {
    return dialog(page).getByRole('button', { name: 'Move Here' });
}

async function openMove(page: Page, path: string): Promise<void> {
    await page.goto(`/note/${path}`);
    await page.getByRole('button', { name: 'Move', exact: true }).click();
    await expect(dialog(page)).toBeVisible();
}

// Holds every listing until the returned function is called, as a slow network would.
async function holdListing(context: BrowserContext): Promise<() => void> {
    let release = (): void => undefined;
    const released = new Promise<void>((resolve) => {
        release = resolve;
    });
    await context.route(`${API_URL}v2/entries**`, async (route) => {
        await released;
        await route.fallback();
    });
    return release;
}

test('moves a note under another, with the files under it', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');

    // Where the note is now, which moving to would change nothing.
    await expect(dialog(page).getByText('Under: Projects')).toBeVisible();
    await expect(dialog(page).getByRole('button', { name: 'Move Here' })).toBeDisabled();
    // Neither itself nor a note under it, nor a file that is no note.
    await expect(parents(page).getByText('Plan', { exact: true })).toHaveCount(0);
    await expect(parents(page).getByText('Step', { exact: true })).toHaveCount(0);
    await expect(parents(page).getByText('.mory/tasks.yaml')).toHaveCount(0);

    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('ideas.md');
    await parents(page).getByText('Ideas', { exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Move Here' }).click();

    await expect(page).toHaveURL(/\/note\/ideas\/plan\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
        { from: 'projects/plan/figure.png', to: 'ideas/plan/figure.png' },
    ]);
    await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
});

test('moves a note to the top level', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan/step.md');

    await parents(page).getByText('Top level (no parent)').click();
    await dialog(page).getByRole('button', { name: 'Move Here' }).click();

    await expect(page).toHaveURL(/\/note\/step\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan/step.md', to: 'step.md' },
    ]);
});

// Opened before the listing has come, as it can be just after the page loads, the dialog knows of
// no note above the note yet, and must not take it for one at the top level.
test('starts from the note it is under once the listing comes', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const release = await holdListing(context);
    await openMove(page, 'projects/plan.md');
    await expect(chosen(page)).toHaveText('Under: projects');
    await expect(moveHere(page)).toBeDisabled();

    release();
    await expect(chosen(page)).toHaveText('Under: Projects');
    await expect(dialog(page).locator('.v-list-item--active')).toContainText('projects.md');
    await expect(moveHere(page)).toBeDisabled();
});

// The renames are worked out from the listing: before it has come, the dialog knows of none of the
// files under the note, and would move it without them.
test('moves nothing until the listing has come', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await holdListing(context);
    await openMove(page, 'projects/plan.md');
    await expect(parents(page)).toContainText('Listing the notes…');
    await parents(page).getByText('Top level (no parent)').click();
    await expect(chosen(page)).toHaveText('Under: Top level');
    await expect(moveHere(page)).toBeDisabled();

    release();
    await moveHere(page).click();
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'plan.md' },
        { from: 'projects/plan/step.md', to: 'plan/step.md' },
        { from: 'projects/plan/figure.png', to: 'plan/figure.png' },
    ]);
});

// The page lists the files once as it loads, and the dialog again as it opens.
test('takes along a note added under it since the page was listed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('navigation', { name: 'Note breadcrumbs' }).getByRole('link', { name: 'Projects' })).toBeVisible();
    // Written as from another device.
    await page.evaluate(async (url) => {
        await fetch(url, { method: 'PUT', body: JSON.stringify({ Save: { content: '# Later\n' } }) });
    }, `${API_URL}notes/projects/plan/later.md`);

    await page.getByRole('button', { name: 'Move', exact: true }).click();
    await parents(page).getByText('ideas.md', { exact: true }).click();
    await moveHere(page).click();
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
        { from: 'projects/plan/figure.png', to: 'ideas/plan/figure.png' },
        { from: 'projects/plan/later.md', to: 'ideas/plan/later.md' },
    ]);
});

// The tree draws such a note under its directory, which no row stands for: the top level is
// somewhere else, for the reader to choose.
test('moves a note in a directory no note covers only once a parent is chosen', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, 'loose/orphan.md': '# Orphan\n' });
    await openMove(page, 'loose/orphan.md');
    await expect(parents(page).getByText('ideas.md', { exact: true })).toBeVisible();
    await expect(chosen(page)).toHaveText('Under: loose');
    await expect(chosen(page)).toHaveAttribute('title', 'loose/');
    await expect(dialog(page).locator('.v-list-item--active')).toHaveCount(0);
    await expect(moveHere(page)).toBeDisabled();

    await parents(page).getByText('Top level (no parent)').click();
    await moveHere(page).click();
    await expect(page).toHaveURL(/\/note\/orphan\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'loose/orphan.md', to: 'orphan.md' },
    ]);
});

test('marks where the note is, at the top level too', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await expect(parents(page).getByText('Current')).toHaveCount(1);
    await expect(parents(page).locator('.v-list-item').filter({ hasText: 'Current' })).toContainText('projects.md');

    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();
    await openMove(page, 'ideas.md');
    await expect(parents(page).getByText('Current')).toHaveCount(1);
    await expect(parents(page).locator('.v-list-item').filter({ hasText: 'Current' })).toContainText('Top level (no parent)');
});

test('refuses a move onto a file already there', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'ideas.md');

    await parents(page).getByText('Archive', { exact: true }).click();

    await expect(dialog(page).getByRole('alert')).toHaveText('There is already a file at archive/ideas.md.');
    await expect(dialog(page).getByRole('button', { name: 'Move Here' })).toBeDisabled();
    expect(repository.renames).toEqual([]);
});

test('offers no move for a file of the application', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/.mory/tasks.yaml');

    await expect(page.getByRole('button', { name: 'Rename' })).not.toHaveClass(/v-icon-btn--disabled/);
    await expect(page.getByRole('button', { name: 'Move', exact: true })).toHaveClass(/v-icon-btn--disabled/);
});
