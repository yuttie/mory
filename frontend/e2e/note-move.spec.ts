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
    return dialog(page).getByRole('listbox', { name: 'Places' });
}

function newFolder(page: Page): Locator {
    return dialog(page).getByRole('textbox', { name: 'New folder' });
}

// Where the button beside it moves the note.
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

// Done opening: Vuetify leaves an Escape pressed while its dialog scales in unanswered.
async function settled(page: Page): Promise<void> {
    const content = dialog(page).locator('.v-overlay__content');
    await expect.poll(() => content.evaluate((element) => element.getAnimations().length)).toBe(0);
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
    await expect(chosen(page)).toHaveText('Under: Projects');
    await expect(moveHere(page)).toBeDisabled();
    // Neither itself nor a note under it, nor a file that is no note, nor one of the application's:
    // the note it is under first, and the rest as they come.
    await expect(parents(page).getByRole('option')).toHaveText([
        'Top level (no parent)',
        /^Projects\s*projects\.md\s*Current$/,
        /^Archive\s*archive\.md$/,
        /^Old ideas\s*archive\/ideas\.md$/,
        /^Ideas\s*ideas\.md$/,
    ]);

    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('ideas.md');
    await parents(page).getByText('Ideas', { exact: true }).click();
    await moveHere(page).click();

    await expect(page).toHaveURL(/\/note\/ideas\/plan\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/figure.png', to: 'ideas/plan/figure.png' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
    ]);
    await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
});

test('moves a note to the top level', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan/step.md');

    await parents(page).getByText('Top level (no parent)').click();
    await moveHere(page).click();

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
    await expect(chosen(page)).toHaveText('In: projects');
    await expect(moveHere(page)).toBeDisabled();

    release();
    await expect(chosen(page)).toHaveText('Under: Projects');
    await expect(parents(page).getByRole('option', { selected: true })).toContainText('projects.md');
    await expect(moveHere(page)).toBeDisabled();
});

// The renames are worked out from the listing: before it has come, the dialog knows of none of the
// files under the note, and would move it without them.
test('moves nothing until the listing has come', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const release = await holdListing(context);
    await openMove(page, 'projects/plan.md');
    await expect(dialog(page).getByRole('status')).toHaveText('Listing the notes…');
    await parents(page).getByText('Top level (no parent)').click();
    await expect(chosen(page)).toHaveText('Under: Top level');
    await expect(moveHere(page)).toBeDisabled();

    release();
    await moveHere(page).click();
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'plan.md' },
        { from: 'projects/plan/figure.png', to: 'plan/figure.png' },
        { from: 'projects/plan/step.md', to: 'plan/step.md' },
    ]);
});

// The page lists the files once as it loads, and the dialog again as it opens.
test('takes along a note added under it since the page was listed', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/projects/plan.md');
    await expect(page.getByRole('navigation', { name: 'Note breadcrumbs' }).getByRole('link', { name: 'Projects' })).toBeVisible();
    // Written as from another device.
    await page.evaluate(async (url) => {
        await fetch(url, { method: 'PUT', body: JSON.stringify({ Save: { content: '# Later\n', message: 'Elsewhere' } }) });
    }, `${API_URL}notes/projects/plan/later.md`);

    await page.getByRole('button', { name: 'Move', exact: true }).click();
    await parents(page).getByText('ideas.md', { exact: true }).click();
    await moveHere(page).click();
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'ideas/plan.md' },
        { from: 'projects/plan/figure.png', to: 'ideas/plan/figure.png' },
        { from: 'projects/plan/later.md', to: 'ideas/plan/later.md' },
        { from: 'projects/plan/step.md', to: 'ideas/plan/step.md' },
    ]);
});

// The tree draws such a note in a folder, which a row stands for as a note's does: the top level
// is somewhere else, for the reader to choose.
test('moves a note out of a folder no note covers only once another place is chosen', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, 'loose/orphan.md': '# Orphan\n' });
    await openMove(page, 'loose/orphan.md');
    await expect(parents(page).getByText('ideas.md', { exact: true })).toBeVisible();
    await expect(chosen(page)).toHaveText('In: loose');
    await expect(chosen(page)).toHaveAttribute('title', 'loose/');
    await expect(parents(page).getByRole('option', { selected: true })).toHaveText(/^loose\s*loose\/\s*Current$/);
    await expect(moveHere(page)).toBeDisabled();

    await parents(page).getByText('Top level (no parent)').click();
    await moveHere(page).click();
    await expect(page).toHaveURL(/\/note\/orphan\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'loose/orphan.md', to: 'orphan.md' },
    ]);
});

// A folder no note covers is a place as a note is, found and chosen alike, and dated by the newest
// file in it: here every file has one time, so the places are in the order of their paths.
test('moves a note into a folder no note covers', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, 'loose/deep/orphan.md': '# Orphan\n' });
    await openMove(page, 'ideas.md');
    await expect(parents(page).getByRole('option')).toHaveText([
        /^Top level \(no parent\)\s*Current$/,
        /^Archive\s*archive\.md$/,
        /^Old ideas\s*archive\/ideas\.md$/,
        /^loose\s*loose\/$/,
        /^deep\s*loose\/deep\/$/,
        /^Orphan\s*loose\/deep\/orphan\.md$/,
        /^Projects\s*projects\.md$/,
        /^Plan\s*projects\/plan\.md$/,
        /^Step\s*projects\/plan\/step\.md$/,
    ]);
    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('deep/');
    await parents(page).getByRole('option', { name: /^deep / }).click();
    await expect(chosen(page)).toHaveText('In: deep');
    await expect(chosen(page)).toHaveAttribute('title', 'loose/deep/');
    await moveHere(page).click();

    await expect(page).toHaveURL(/\/note\/loose\/deep\/ideas\.md$/);
    await expect.poll(() => repository.renames).toEqual([{ from: 'ideas.md', to: 'loose/deep/ideas.md' }]);
});

// Git keeps no empty directory, so a folder is made by moving the note into it, in the place chosen.
test('moves a note into a new folder made in the place chosen', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const asked: unknown[] = [];
    page.on('request', (request) => {
        if (request.url() === `${API_URL}v2/note-moves`) {
            asked.push(request.postDataJSON());
        }
    });
    await openMove(page, 'projects/plan.md');
    await parents(page).getByRole('option', { name: /^Archive / }).click();
    await newFolder(page).fill('2026/');
    await expect(chosen(page)).toHaveText('In: 2026 (new)');
    await expect(chosen(page)).toHaveAttribute('title', 'archive/2026/');
    // The row of the place it is made in stays chosen.
    await expect(parents(page).getByRole('option', { selected: true })).toHaveAccessibleName(/^Archive/);
    await expect(moveHere(page)).toBeEnabled();
    await newFolder(page).press('Enter');

    await expect(page).toHaveURL(/\/note\/archive\/2026\/plan\.md$/);
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'archive/2026/plan.md' },
        { from: 'projects/plan/figure.png', to: 'archive/2026/plan/figure.png' },
        { from: 'projects/plan/step.md', to: 'archive/2026/plan/step.md' },
    ]);
    expect(asked.at(-1)).toEqual({ path: 'projects/plan.md', folder: 'archive/2026', dry_run: false });
});

// Where the note already is, a folder typed there is a move all the same, and one already there
// is not new.
test('says whether the folder typed is there already', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'ideas.md');
    await newFolder(page).fill('projects/plan');
    await expect(chosen(page)).toHaveText('In: plan');
    await expect(chosen(page)).toHaveAttribute('title', 'projects/plan/');
    await expect(moveHere(page)).toBeEnabled();
    await newFolder(page).clear();
    await expect(chosen(page)).toHaveText('Under: Top level');
    await expect(moveHere(page)).toBeDisabled();
});

test('marks where the note is, at the top level too', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await expect(parents(page).getByText('Current')).toHaveCount(1);
    await expect(parents(page).getByRole('option').filter({ hasText: 'Current' })).toContainText('projects.md');

    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();
    await openMove(page, 'ideas.md');
    await expect(parents(page).getByText('Current')).toHaveCount(1);
    await expect(parents(page).getByRole('option').filter({ hasText: 'Current' })).toContainText('Top level (no parent)');
});

// One to choose, as a screen reader says it.
test('offers the parents as options, the one chosen selected', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    const options = parents(page).getByRole('option');
    const selected = parents(page).getByRole('option', { selected: true });
    await expect(options).toHaveCount(5);
    await expect(selected).toHaveAccessibleName(/^Projects/);

    await parents(page).getByRole('option', { name: /^Ideas / }).click();
    await expect(selected).toHaveCount(1);
    await expect(selected).toHaveAccessibleName(/^Ideas/);
    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('nothing like it');
    await expect(dialog(page).getByRole('status')).toHaveText('Nothing matches.');
    await expect(options).toHaveText(['Top level (no parent)']);
});

test('moves a note with the keyboard alone', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await expect(dialog(page).getByRole('textbox', { name: 'Search notes' })).toBeFocused();
    await expect(chosen(page)).toHaveText('Under: Projects');

    await page.keyboard.press('Tab');
    await expect(parents(page).getByRole('option', { name: 'Top level (no parent)' })).toBeFocused();
    // Past the note it is under, which is listed first, to the first of the rest.
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(chosen(page)).toHaveText('Under: Archive');
    // Once moried has said the move can be made: Tab passes a button still disabled. Past the
    // field for a new folder and Cancel.
    await expect(moveHere(page)).toBeEnabled();
    await page.keyboard.press('Tab');
    await expect(newFolder(page)).toBeFocused();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(moveHere(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(() => repository.renames).toEqual([
        { from: 'projects/plan.md', to: 'archive/plan.md' },
        { from: 'projects/plan/figure.png', to: 'archive/plan/figure.png' },
        { from: 'projects/plan/step.md', to: 'archive/plan/step.md' },
    ]);
});

test('names a note whose heading is empty by its file name', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'blank.md': '# \n' });
    await openMove(page, 'projects/plan.md');
    const blank = parents(page).getByRole('option').filter({ hasText: 'blank.md' });
    await expect(blank.locator('.v-list-item-title')).toHaveText('blank.md');
    await blank.click();
    await expect(chosen(page)).toHaveText('Under: blank.md');

    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();
    await openMove(page, 'blank.md');
    await expect(dialog(page).getByText('Select where to put blank.md: under a note, or in a folder.')).toBeVisible();
});

// Escape gives up a reading being composed, and leaves the dialog open.
test('leaves Escape to an input method while it composes', async ({ context, page, browserName }) => {
    test.skip(browserName !== 'chromium', 'Composes through the DevTools protocol, which only Chromium speaks.');
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    const search = dialog(page).getByRole('textbox', { name: 'Search notes' });
    await expect(search).toBeFocused();
    await settled(page);
    const devtools = await context.newCDPSession(page);
    await devtools.send('Input.imeSetComposition', { text: 'あい', selectionStart: 2, selectionEnd: 2 });
    await expect(search).toHaveValue('あい');
    await page.keyboard.press('Escape');
    await expect(page.locator('.v-overlay--active[role="dialog"]')).toHaveCount(1);
    await expect(search).toBeFocused();

    await devtools.send('Input.insertText', { text: 'ideas' });
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
});

// The button keeps the focus while the dialog closes.
test('moves once for Enter pressed twice', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    const asked: string[] = [];
    page.on('request', (request) => {
        if (request.url() === `${API_URL}v2/note-moves` && request.postDataJSON().dry_run !== true) {
            asked.push(request.url());
        }
    });
    await openMove(page, 'projects/plan.md');
    await parents(page).getByRole('option', { name: /^Ideas / }).click();
    await expect(moveHere(page)).toBeEnabled();
    await moveHere(page).focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');

    await expect.poll(() => repository.renames).toHaveLength(3);
    expect(asked).toHaveLength(1);
    await expect(page).toHaveURL(/\/note\/ideas\/plan\.md$/);
});

// The view opens the dialog without making the button its activator, which Vuetify would give the
// focus back to.
test('gives the focus back to the button it was opened with', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    const move = page.getByRole('button', { name: 'Move', exact: true });
    await expect(dialog(page).getByRole('textbox', { name: 'Search notes' })).toBeFocused();
    await settled(page);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(move).toBeFocused();

    await move.press('Enter');
    await expect(dialog(page).getByRole('textbox', { name: 'Search notes' })).toBeFocused();
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(move).toBeFocused();
});

// The latest changed first, found by the words of its title or its path, and no more of them drawn
// than a search for a word or two leaves.
test('finds a parent by its title or its path', async ({ context, page }) => {
    const many = Object.fromEntries(Array.from({ length: 60 }, (_, i) => [`many/${i}.md`, `# Many ${i}\n`]));
    const times = Object.fromEntries(Array.from(
        { length: 60 },
        (_, i) => [`many/${i}.md`, `2026-10-01T09:${String(59 - i).padStart(2, '0')}:00+00:00`],
    ));
    await mockBackend(context, { ...NOTES, ...many }, { times });
    await openMove(page, 'ideas.md');
    const paths = parents(page).getByRole('option').locator('.v-list-item-subtitle');
    await expect(paths).toHaveCount(50);
    // The folder they are in, as new as the newest of them, and then they.
    await expect(paths.first()).toHaveText('many/');
    await expect(paths.nth(1)).toHaveText('many/0.md');
    await expect(paths.last()).toHaveText('many/48.md');
    await expect(dialog(page).getByRole('status')).toHaveText('16 more: search to find one.');

    const search = dialog(page).getByRole('textbox', { name: 'Search notes' });
    await search.fill('many 7');
    await expect(paths).toHaveText(['many/7.md', 'many/17.md', 'many/27.md', 'many/37.md', 'many/47.md', 'many/57.md']);
    await expect(dialog(page).getByRole('status')).toHaveText('');
    await search.fill('archive/');
    await expect(paths).toHaveText(['archive/ideas.md']);
    await dialog(page).getByRole('button', { name: 'Clear Search notes' }).click();
    await expect(paths).toHaveCount(50);
});

// A search may leave the row of the parent chosen out, and the button moves the note there all the
// same.
test('names the parent chosen beside the button, though a search leaves its row out', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await parents(page).getByRole('option', { name: /^Ideas / }).click();
    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('archive');
    await expect(parents(page).getByRole('option', { name: /^Ideas / })).toHaveCount(0);
    await expect(chosen(page)).toHaveText('Under: Ideas');
    await expect(chosen(page)).toHaveAttribute('title', 'ideas.md');
    await expect(moveHere(page)).toHaveAccessibleDescription('Under: Ideas');

    await moveHere(page).click();
    await expect.poll(() => repository.renames.map(({ to }) => to)).toEqual([
        'ideas/plan.md',
        'ideas/plan/figure.png',
        'ideas/plan/step.md',
    ]);
});

test('starts each opening anew, and moves nothing on Cancel', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await dialog(page).getByRole('textbox', { name: 'Search notes' }).fill('ideas');
    await parents(page).getByRole('option', { name: /^Ideas / }).click();
    await expect(chosen(page)).toHaveText('Under: Ideas');
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();

    await page.getByRole('button', { name: 'Move', exact: true }).click();
    await expect(dialog(page).getByRole('textbox', { name: 'Search notes' })).toHaveValue('');
    await expect(chosen(page)).toHaveText('Under: Projects');
    await expect(moveHere(page)).toBeDisabled();
    expect(repository.renames).toEqual([]);
});

// What the dialog draws at each frame from Cancel until it has gone: its rows, and the label.
test('scales out with the rows it had', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openMove(page, 'projects/plan.md');
    await expect(chosen(page)).toHaveText('Under: Projects');
    await settled(page);
    await page.evaluate(() => {
        const drawn: string[] = [];
        (window as unknown as { drawn: string[] }).drawn = drawn;
        const record = (): void => {
            const options = [...document.querySelectorAll('[role="listbox"][aria-label="Places"] [role="option"]')];
            const label = document.querySelector('.chosen-parent')?.textContent ?? '';
            drawn.push(options.length === 0 ? 'gone' : `${options.length} options, ${label}`);
            if (options.length > 0) {
                requestAnimationFrame(record);
            }
        };
        requestAnimationFrame(record);
    });
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toBeHidden();
    const drawn = await page.evaluate(() => (window as unknown as { drawn: string[] }).drawn);
    expect([...new Set(drawn)]).toEqual(['5 options, Under: Projects', 'gone']);
});

test('refuses a move onto a file already there', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openMove(page, 'ideas.md');

    await parents(page).getByText('Archive', { exact: true }).click();

    await expect(dialog(page).getByRole('alert')).toHaveText('archive/ideas.md already exists');
    await expect(chosen(page)).toHaveText('Under: Archive');
    await expect(moveHere(page)).toBeDisabled();
    expect(repository.renames).toEqual([]);
});

test('offers no move for a file of the application', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/.mory/tasks.yaml');

    await expect(page.getByRole('button', { name: 'Rename' })).not.toHaveClass(/v-icon-btn--disabled/);
    await expect(page.getByRole('button', { name: 'Move', exact: true })).toHaveClass(/v-icon-btn--disabled/);
});
