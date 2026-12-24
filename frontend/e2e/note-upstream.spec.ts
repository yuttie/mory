import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { API_URL, mockBackend } from './backend';
import { CREATED_AT } from './creation';

// A note is saved over the version it was read as, and over no other. One changed elsewhere since
// -- on another device, through MCP -- is not written over until the reader says so, and moried is
// what checks, as it writes: read and compared in the browser first, a change landing in between
// went unseen.

const PATH = 'notes/note.md';
const URL = `${API_URL}notes/${PATH}`;

async function open(page: Page): Promise<void> {
    await page.goto(`/note/${PATH}`);
    await expect(page.getByRole('heading', { name: 'Note' })).toBeVisible();
    // The heading shows before the load ends, and what is typed until then the load replaces.
    await expect(page.getByRole('progressbar')).toBeHidden();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
}

async function type(page: Page, text: string): Promise<void> {
    await page.locator('.cm-content').click();
    await page.keyboard.type(text);
}

// Written, or deleted, as from another device.
async function elsewhere(page: Page, content: string | null): Promise<void> {
    await page.evaluate(async ([url, content]) => {
        await fetch(url as string, content === null
            ? { method: 'DELETE' }
            : { method: 'PUT', body: JSON.stringify({ Save: { content, message: 'Elsewhere' } }) });
    }, [URL, content]);
}

test('saves over the note it read without asking', async ({ context, page }) => {
    const repository = await mockBackend(context, { [PATH]: '# Note\n' });
    const reads: string[] = [];
    page.on('request', (request) => {
        if (request.method() === 'GET' && request.url().endsWith(PATH)) {
            reads.push(request.url());
        }
    });
    await open(page);
    const read = reads.length;
    await type(page, 'One.');
    await page.getByTitle('Save').click();
    await expect.poll(() => repository.writes).toHaveLength(1);
    // And over the version that save left, the note not being read again in between.
    await type(page, 'Two.');
    await page.getByTitle('Save').click();
    await expect.poll(() => repository.writes).toHaveLength(2);
    expect(repository.writes[1].content).toContain('Two.');
    expect(reads).toHaveLength(read);
    await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('asks before saving over a note changed elsewhere', async ({ context, page }) => {
    const repository = await mockBackend(context, { [PATH]: '# Note\n' });
    await open(page);
    await type(page, 'Mine.');
    await elsewhere(page, '# Note\n\nTheirs.\n');
    await page.getByTitle('Save').click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Really overwrite note?');
    expect(repository.writes.map((write) => write.content)).toEqual(['# Note\n\nTheirs.\n']);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toBeHidden();
    expect(repository.writes).toHaveLength(1);

    await page.getByTitle('Save').click();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(() => repository.writes).toHaveLength(2);
    expect(repository.writes[1].content).toContain('Mine.');
    // What was saved is the version the next save is over.
    await type(page, 'More.');
    await page.getByTitle('Save').click();
    await expect.poll(() => repository.writes).toHaveLength(3);
    await expect(dialog).toBeHidden();
});

// The reader agreed to write over what they were told of, not over whatever came after.
test('asks again when the note changes once more before the reader answers', async ({ context, page }) => {
    const repository = await mockBackend(context, { [PATH]: '# Note\n' });
    await open(page);
    await type(page, 'Mine.');
    await elsewhere(page, '# Note\n\nTheirs.\n');
    await page.getByTitle('Save').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Really overwrite note?');
    await elsewhere(page, '# Note\n\nTheirs, again.\n');
    await dialog.getByRole('button', { name: 'OK' }).click();

    // Refused once more, and asked once more.
    await expect.poll(() => repository.writes).toHaveLength(2);
    await page.waitForTimeout(300);
    await expect(dialog).toContainText('Really overwrite note?');
    expect(repository.writes.map((write) => write.content)).toEqual(['# Note\n\nTheirs.\n', '# Note\n\nTheirs, again.\n']);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(() => repository.writes).toHaveLength(3);
    expect(repository.writes[2].content).toContain('Mine.');
});

test('asks before making anew a note deleted elsewhere', async ({ context, page }) => {
    const repository = await mockBackend(context, { [PATH]: '# Note\n' });
    await open(page);
    await type(page, 'Mine.');
    await elsewhere(page, null);
    await page.getByTitle('Save').click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Really create a new note?');
    expect(repository.writes).toEqual([]);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(() => repository.writes).toHaveLength(1);
    expect(repository.writes[0].content).toContain('Mine.');
});

test('asks before saving a new note over one made there meanwhile', async ({ context, page }) => {
    const repository = await mockBackend(context, {});
    await page.goto(`/note/${PATH}?mode=create`);
    await type(page, 'Mine.');
    await elsewhere(page, '# Theirs\n');
    await page.getByTitle('Save').click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Really overwrite note?');
    const theirs = `---\ncreated_at: ${CREATED_AT}\n---\n\n# Theirs\n`;
    expect(repository.writes.map((write) => write.content)).toEqual([theirs]);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(() => repository.writes).toHaveLength(2);
    // The text is this reader's, and the note's time the one it was made with.
    expect(repository.writes[1].content).toContain('Mine.');
    expect(repository.writes[1].content).toContain(`created_at: ${CREATED_AT}\n`);
});

// A note made anew is a new note, whose time moried gives: the one the deleted note carried is not
// taken for it, and the reader is told what to do rather than given another time unasked.
test('says why a note deleted elsewhere is not made anew with the time it had', async ({ context, page }) => {
    const repository = await mockBackend(context, { [PATH]: '---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# Note\n' });
    await open(page);
    await type(page, 'Mine.');
    await elsewhere(page, null);
    await page.getByTitle('Save').click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Really create a new note?');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'a new note is given its `created_at` by moried' })).toBeVisible();
    expect(repository.writes).toEqual([]);
});

// A save answered once the reader has left for another note is of the note they left: the view
// holds the other one by then, read at its own version, which that answer says nothing of.
test('leaves the note moved to as it was read when the one left is saved meanwhile', async ({ context, page }) => {
    const other = 'notes/other.md';
    const repository = await mockBackend(context, { [PATH]: '# Note\n', [other]: '# Other\n' });
    let answer = (): void => {};
    const answered = new Promise<void>((resolve) => {
        answer = resolve;
    });
    await page.route(URL, async (route) => {
        if (route.request().method() === 'PUT') {
            await answered;
        }
        await route.fallback();
    });
    await open(page);
    await type(page, 'Mine.');
    await page.getByTitle('Save').click();

    // A move within the app, as a link in the note makes, while the save is under way.
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, `/note/${other}`);
    await page.getByRole('dialog').filter({ hasText: 'Leave without saving?' }).getByRole('button', { name: 'Leave' }).click();
    await expect(page.getByRole('heading', { name: 'Other' })).toBeVisible();
    answer();
    await expect.poll(() => repository.writes).toHaveLength(1);
    expect(repository.writes[0]).toEqual({ path: PATH, content: '# Note\nMine.' });

    // Nothing to save in it, and an edit is saved over the version it was read as, unasked.
    const save = page.getByTitle('Save');
    await page.waitForTimeout(300);
    await expect(save).toHaveClass(/v-icon-btn--disabled/);
    await expect(page.getByRole('progressbar')).toBeHidden();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await type(page, 'Theirs.');
    await save.click();
    await expect.poll(() => repository.writes).toHaveLength(2);
    expect(repository.writes[1].path).toBe(other);
    expect(repository.writes[1].content).toContain('Theirs.');
    await expect(page.getByRole('dialog')).toHaveCount(0);
});

// As typed and saved here, changed elsewhere, and changed back.
test('shows a note read again that reads as it was last typed', async ({ context, page }) => {
    await context.addInitScript(() => localStorage.setItem('use-simple-editor', 'true'));
    const repository = await mockBackend(context, { [PATH]: '# Note\n' });
    await open(page);
    await page.locator('textarea.simple-editor').fill('# Note\n\nMine.\n');
    await page.getByTitle('Save').click();
    await expect.poll(() => repository.writes).toHaveLength(1);
    for (const line of ['Theirs.', 'Mine.']) {
        await elsewhere(page, `# Note\n\n${line}\n`);
        await page.getByTitle('Reload').click();
        await expect(page.locator('textarea.simple-editor')).toHaveValue(`# Note\n\n${line}\n`);
        await expect(page.getByRole('paragraph').filter({ hasText: line })).toBeVisible();
    }
});
