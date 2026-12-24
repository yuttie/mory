import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { API_URL, mockBackend, uuid } from './backend';

const TASK = uuid(1);
const NOTES = {
    [`.tasks/${TASK}.md`]: ['---', 'task:', '  status:', '    kind: todo', '---', '', '# Write the report', ''].join('\n'),
};

// Whether the menu lies wholly below or wholly above the chip, measured once its opening
// transition and Vuetify's placement have finished.
async function besideChip(page: Page, chip: Locator, menu: Locator): Promise<boolean> {
    await expect.poll(() => menu.evaluate((element) => element.getAnimations().length)).toBe(0);
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    const c = (await chip.boundingBox())!;
    const m = (await menu.boundingBox())!;
    return m.y >= c.y + c.height - 1 || m.y + m.height <= c.y + 1;
}

// The editor's dialog grows into place as it opens, and a box measured meanwhile is scaled with it.
async function editorSettled(page: Page): Promise<void> {
    const dialog = page.locator('.v-overlay__content').filter({ has: page.locator('.task-editor-next') });
    await expect.poll(() => dialog.evaluate((element) => element.getAnimations().length)).toBe(0);
}

// The assessment waits behind its score in the editor's header, and a note suggestion added from
// it leaves it open for the next.
test('shows the assessment from its score, open while suggestions go into the note', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/assess-task`, (route) => route.fulfill({
        json: {
            quality_score: 6,
            feedback: 'Say which report.',
            suggestions: ['Name its audience.'],
            note_suggestions: ['## Scope'],
        },
    }));
    await page.goto(`/tasks-next/${TASK}/descendants/status?task=${TASK}`);
    const chip = page.getByRole('button', { name: 'Task assessment: 6.0 out of 10' });
    await expect(chip).toBeVisible();
    await expect(page.getByText('Say which report.')).toHaveCount(0);

    await chip.click();
    const assessment = page.locator('.assessment');
    await expect(assessment.getByText('Say which report.')).toBeVisible();
    await expect(chip).toHaveAccessibleName('Task assessment: 6.0 out of 10');
    await expect(assessment.getByText('Name its audience.')).toBeVisible();
    await assessment.getByRole('button', { name: 'Add to note: ## Scope' }).click();
    await expect(page.locator('.cm-content')).toHaveText('## Scope');
    await expect(chip).toHaveAttribute('aria-expanded', 'true');
    // The note lies behind the menu, so the button says the suggestion is in it, and adds it once.
    const added = assessment.getByRole('button', { name: 'In the note: ## Scope' });
    await expect(added).toHaveAttribute('aria-disabled', 'true');
    // Forced, as Playwright will not press what says it is disabled: the press must change nothing.
    await added.click({ force: true });
    await expect(page.locator('.cm-content')).toHaveText('## Scope');
});

// Vuetify shifts a menu too tall for the room below its activator up over the activator. A long
// assessment is capped to stay beside its chip instead, and scrolls, also once the window has
// shrunk under it while open.
test('keeps a long assessment beside its chip as the window shrinks', async ({ context, page }) => {
    await page.setViewportSize({ width: 1280, height: 640 });
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/assess-task`, (route) => route.fulfill({
        json: {
            quality_score: 6,
            feedback: 'Say which report.',
            suggestions: Array.from({ length: 30 }, (_, i) => `Suggestion ${i + 1}, long enough to wrap onto a second line of the menu.`),
            note_suggestions: [],
        },
    }));
    await page.goto(`/tasks-next/${TASK}/descendants/status?task=${TASK}`);
    const chip = page.getByRole('button', { name: 'Task assessment: 6.0 out of 10' });
    await chip.click();
    const card = page.locator('.assessment');
    await expect(card.getByText('Suggestion 1,')).toBeVisible();
    const menu = page.locator('.v-overlay__content').filter({ has: card });
    expect(await besideChip(page, chip, menu)).toBe(true);
    expect(await card.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(true);

    await page.setViewportSize({ width: 1280, height: 420 });
    expect(await besideChip(page, chip, menu)).toBe(true);
});

// The assessment reloads on every pause in typing the title. Were the chip to change its width
// meanwhile, its row could rewrap and move the field being typed in.
test('keeps the chip its width while the assessment loads', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    let answer = () => {};
    await page.route(`${API_URL}v2/assess-task`, async (route) => {
        await new Promise<void>((resolve) => {
            answer = resolve;
        });
        await route.fulfill({ json: { quality_score: 6, feedback: '', suggestions: [], note_suggestions: [] } });
    });
    await page.goto(`/tasks-next/${TASK}/descendants/status?task=${TASK}`);
    const chip = page.locator('.editor-overview').getByRole('button');
    await expect(chip).toBeVisible();
    await editorSettled(page);
    const width = (await chip.boundingBox())!.width;

    answer();
    await expect(chip).toContainText('6.0/10');
    expect((await chip.boundingBox())!.width).toBe(width);

    const reloading = page.waitForRequest(`${API_URL}v2/assess-task`);
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Write the annual report');
    await reloading;
    expect((await chip.boundingBox())!.width).toBe(width);
    await expect(chip.locator('.assessment-loading')).toBeVisible();
    answer();
});

// Where the buttons above it drop their labels, the chip drops its word too, and so fits beside
// the progress bar on a phone rather than on a header row of its own. Not yet actionable, the task
// fills the first row with chips and puts its progress on the second.
test('fits the chip beside the progress bar on a phone', async ({ context, page }) => {
    await page.setViewportSize({ width: 360, height: 680 });
    const task = (title: string, fields: string[] = []) => ['---', 'task:', '  status:', '    kind: todo', ...fields, '---', '', `# ${title}`, ''].join('\n');
    await mockBackend(context, {
        [`.tasks/${TASK}.md`]: task('Write the report', ['  available_from: 2099-01-01']),
        [`.tasks/${TASK}/${uuid(2)}.md`]: task('Outline it'),
    });
    await page.goto(`/tasks-next/${TASK}/descendants/status?task=${TASK}`);
    const chip = page.getByRole('button', { name: 'Task assessment: 8.0 out of 10' });
    await expect(chip).toBeVisible();
    const c = (await chip.boundingBox())!;
    const p = (await page.locator('.header-progress').boundingBox())!;
    expect(c.y < p.y + p.height && p.y < c.y + c.height).toBe(true);
});

// Answers each assessment only once told to, by the title it was asked for, with a score of its own.
async function holdAssessments(page: Page, scores: Record<string, number>): Promise<(title: string) => Promise<void>> {
    const releases: Record<string, () => void> = {};
    const released = Object.fromEntries(Object.keys(scores).map((title) => [title, new Promise<void>((resolve) => {
        releases[title] = resolve;
    })]));
    const titleOf = (body: string) => Object.keys(scores).find((title) => body.includes(title)) as string;
    await page.route(`${API_URL}v2/assess-task`, async (route) => {
        const title = titleOf(route.request().postData() ?? '');
        await released[title];
        await route.fulfill({ json: { quality_score: scores[title], feedback: '', suggestions: [], note_suggestions: [] } });
    });
    return async (title) => {
        const answered = page.waitForResponse((response) => response.url().endsWith('/v2/assess-task') && titleOf(response.request().postData() ?? '') === title);
        releases[title]();
        await answered;
        await page.waitForTimeout(200);
    };
}

// The editor is one for every task opened in it, and each is assessed as it opens.
test('shows no assessment of the task open before', async ({ context, page }) => {
    const other = uuid(2);
    await mockBackend(context, { ...NOTES, [`.tasks/${other}.md`]: NOTES[`.tasks/${TASK}.md`].replace('Write the report', 'Book a train') });
    const answer = await holdAssessments(page, { 'Write the report': 1, 'Book a train': 9 });
    const list = '/tasks-next/_/descendants/status';
    const asked = page.waitForRequest(`${API_URL}v2/assess-task`);
    await page.goto(`${list}?task=${TASK}`);
    await asked;
    await page.evaluate((to) => {
        const app = document.querySelector('#app') as unknown as {
            __vue_app__: { config: { globalProperties: { $router: { push: (to: string) => Promise<unknown> } } } },
        };
        void app.__vue_app__.config.globalProperties.$router.push(to);
    }, `${list}?task=${other}`);
    await expect(page.getByRole('textbox', { name: 'Title', exact: true })).toHaveValue('Book a train');
    const chip = page.locator('.editor-overview').getByRole('button', { name: /^Task assessment/ });
    await answer('Write the report');
    await expect(chip).toHaveAccessibleName('Task assessment: loading');
    await answer('Book a train');
    await expect(chip).toHaveAccessibleName('Task assessment: 9.0 out of 10');
});

test('shows the assessment of the title as it now reads, whichever comes last', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    const answer = await holdAssessments(page, { 'Write the report': 1, 'Write it all': 9 });
    const first = page.waitForRequest(`${API_URL}v2/assess-task`);
    await page.goto(`/tasks-next/_/descendants/status?task=${TASK}`);
    await first;
    const second = page.waitForRequest(`${API_URL}v2/assess-task`);
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('Write it all');
    await second;
    const chip = page.locator('.editor-overview').getByRole('button', { name: /^Task assessment/ });
    await answer('Write it all');
    await expect(chip).toHaveAccessibleName('Task assessment: 9.0 out of 10');
    await answer('Write the report');
    await expect(chip).toHaveAccessibleName('Task assessment: 9.0 out of 10');
});
