import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';

import { API_URL, mockBackend, uuid } from './backend';

// A file read without the version it was at -- the answer carried no ETag, which moried always
// sends but whatever stands between may drop -- is never written unchecked: a save sent without a
// version, moried makes whatever the file holds by then, and a change made there since would be
// lost unseen. moried names one for every file, so the stand-in drops it here, for the reads a
// test names.

const PATH = 'notes/note.md';
const NOTE_URL = `${API_URL}notes/${PATH}`;

// Answers the next `times` reads of `path` with `content` and no ETag, and leaves the rest, and
// every other request, to the stand-in.
async function readWithoutVersion(page: Page, path: string, content: string, times = Infinity): Promise<void> {
    let left = times;
    await page.route(`${API_URL}v2/files/${path}`, async (route) => {
        if (route.request().method() !== 'GET' || left === 0) {
            await route.fallback();
            return;
        }
        left -= 1;
        await route.fulfill({ body: content, contentType: 'text/plain' });
    });
}

// What each save of the note by the view asked moried to write over: `null` for none, which moried
// takes as whatever is there.
function savesOf(page: Page): (string | null)[] {
    const saves: (string | null)[] = [];
    page.on('request', (request) => {
        if (request.method() !== 'PUT' || request.url() !== NOTE_URL) {
            return;
        }
        const { Save: save } = request.postDataJSON() as { Save: { message: string; expected_etag?: string } };
        if (save.message !== ELSEWHERE) {
            saves.push(save.expected_etag ?? null);
        }
    });
    return saves;
}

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

// Written as from another device.
const ELSEWHERE = 'Elsewhere';
async function elsewhere(page: Page, content: string): Promise<void> {
    await page.evaluate(async ([url, content, message]) => {
        await fetch(url, { method: 'PUT', body: JSON.stringify({ Save: { content, message } }) });
    }, [NOTE_URL, content, ELSEWHERE]);
}

test.describe('a note read without its version', () => {
    test('is not saved over a change made elsewhere until its reader says so', async ({ context, page }) => {
        const repository = await mockBackend(context, { [PATH]: '# Note\n' });
        await readWithoutVersion(page, PATH, '# Note\n', 1);
        const saves = savesOf(page);
        await open(page);
        await type(page, 'Mine.');
        await elsewhere(page, '# Note\n\nTheirs.\n');
        await page.getByTitle('Save').click();

        const dialog = page.getByRole('dialog');
        await expect(dialog).toContainText('Really overwrite note?');
        expect(repository.writes.map((write) => write.content)).toEqual(['# Note\n\nTheirs.\n']);
        await dialog.getByRole('button', { name: 'OK' }).click();
        await expect.poll(() => repository.writes).toHaveLength(2);
        expect(repository.writes[1].content).toContain('Mine.');
        // Every save named a version: none was made of whatever the note held by then.
        expect(saves).toHaveLength(1);
        expect(saves).not.toContain(null);
    });

    // Read again, it is still what the reader began from, so nothing there is lost by saving over
    // the version that read gives.
    test('is saved over the version it is found at, where it is as it was read', async ({ context, page }) => {
        const repository = await mockBackend(context, { [PATH]: '# Note\n' });
        await readWithoutVersion(page, PATH, '# Note\n', 1);
        const saves = savesOf(page);
        await open(page);
        await type(page, 'Mine.');
        await page.getByTitle('Save').click();

        await expect.poll(() => repository.writes).toHaveLength(1);
        expect(repository.writes[0].content).toContain('Mine.');
        expect(saves).toHaveLength(1);
        expect(saves).not.toContain(null);
        await expect(page.getByRole('dialog')).toHaveCount(0);
    });

    test('is not saved, and its reader told why, where no read gives its version', async ({ context, page }) => {
        const repository = await mockBackend(context, { [PATH]: '# Note\n' });
        await readWithoutVersion(page, PATH, '# Note\n');
        const saves = savesOf(page);
        await open(page);
        await type(page, 'Mine.');
        await page.getByTitle('Save').click();

        await expect(page.getByText(`${PATH} was read without the version it was at, so this save could not be checked against it and was not made.`)).toBeVisible();
        expect(saves).toEqual([]);
        expect(repository.writes).toEqual([]);
        await expect(page.getByRole('dialog')).toHaveCount(0);
        // Still there to copy.
        await expect(page.locator('.cm-content')).toContainText('Mine.');
    });
});

test.describe('a task opened without its version', () => {
    test.use({ timezoneId: 'Asia/Tokyo' });

    const TASK = uuid(3);
    const TASK_PATH = `.tasks/${TASK}.md`;
    const CONTENT = '---\ntask:\n  status:\n    kind: todo\n---\n\n# Errand\n';

    // The editor's dialog, told apart from any other.
    function dialog(page: Page): Locator {
        return page.getByRole('dialog').filter({ has: page.locator('.task-editor-next') });
    }

    // Deleted without a version, moried would remove whatever the task holds by then: one completed
    // through MCP since would go unseen. It names `absent`, which moried refuses, as for a save.
    test('is not deleted, and its reader told why', async ({ context, page }) => {
        await page.clock.setFixedTime(new Date('2026-10-04T03:00:00Z'));
        const repository = await mockBackend(context, { [TASK_PATH]: CONTENT });
        await readWithoutVersion(page, TASK_PATH, CONTENT);
        const deletions: (string | null)[] = [];
        page.on('request', (request) => {
            if (request.url() === `${API_URL}v2/task-deletions`) {
                deletions.push((request.postDataJSON() as { version?: string }).version ?? null);
            }
        });
        await page.goto(`/tasks-next/_/descendants/status?task=${TASK}`);
        await expect(dialog(page).getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Errand');
        await dialog(page).getByRole('button', { name: 'Delete', exact: true }).click();

        await expect(page.getByText('Could not delete "Errand": The task was opened without the version it was read at, so this deletion could not be checked against it and was not made.')).toBeVisible();
        expect(deletions).toEqual(['absent']);
        expect(repository.deletes).toEqual([]);
        await expect(dialog(page).getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Errand');
    });
});
