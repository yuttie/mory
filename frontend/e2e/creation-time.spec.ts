import { expect, test } from '@playwright/test';
import YAML from 'yaml';
import { mockBackend } from './backend';
import { CREATED_AT } from './creation';

test.use({ timezoneId: 'Asia/Tokyo' });

// When a note was made is moried's to say: the web app sends a new note and a new task without a
// time, where the mocked backend, as moried, would refuse one that carried its own.
test('leaves a new note\'s creation time, and a new task\'s, to moried', async ({ context, page }) => {
    await page.clock.setFixedTime(new Date('2026-10-04T05:05:12Z'));
    const repository = await mockBackend(context, { 'meeting.template': '# Meeting\n' });
    await page.goto('/create?from=meeting.template');
    await expect(page).toHaveURL(/\/note\/[0-9a-f-]{36}\.md\?mode=create/);
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(1);
    expect(YAML.parse(repository.writes[0].content.split('---')[1]).created_at).toBe(CREATED_AT);
    // The editor holds the note as moried wrote it, with nothing left to save.
    await expect(page.locator('.cm-content')).toContainText(`created_at: ${CREATED_AT}`);
    // A `v-icon-btn` says it is disabled with a class alone.
    await expect(save).toHaveClass(/v-icon-btn--disabled/);
    await page.goto('/tasks-next');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await page.getByRole('textbox', { name: 'Title', exact: true }).fill('New task');
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    // A task is moried's to make, its creation time included: the web app sends what the task
    // holds and no time of its own.
    await expect.poll(() => repository.taskCreations.length).toBe(1);
    expect(repository.taskCreations[0].map(({ task }) => task)).toEqual([{ title: 'New task', status: { kind: 'backlog' } }]);
});

// Made from another note, a note is a new one all the same: the time the other was made is not its own,
// and moried would refuse it.
for (const [what, address] of [['a copy of a note', '/note/made.md'], ['a note from a template', '/create?from=made.template']] as const) {
    test(`saves ${what} with a creation time of its own`, async ({ context, page }) => {
        const rest = 'tags: [work] # kept\n---\n\n# Made\n';
        const made = `---\ncreated_at: 2020-10-04 14:05:12+09:00\n${rest}`;
        const repository = await mockBackend(context, { 'made.md': made, 'made.template': made });
        await page.goto(address);
        await expect(page.getByRole('heading', { name: 'Made' })).toBeVisible();
        if (address === '/note/made.md') {
            await page.getByRole('listitem').filter({ hasText: /^Add$/ }).first().click();
            await page.locator('a[href="/create?from=made.md"]').click();
        }
        await expect(page).toHaveURL(/\/note\/[0-9a-f-]{36}\.md\?mode=create/);
        await expect(page.locator('.cm-line')).toHaveText(['---', 'tags: [work] # kept', '---', '', '# Made', '']);
        const save = page.getByRole('button', { name: 'Save', exact: true });
        await save.click();
        await expect.poll(() => repository.writes.map((write) => write.content)).toEqual([`---\ncreated_at: ${CREATED_AT}\n${rest}`]);
    });
}

test('reports malformed new-note frontmatter and allows a corrected save', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'broken.template': '---\ntags: [\n---\n# Broken\n' });
    await page.goto('/create?from=broken.template');
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await save.click();
    // moried refuses it, having no frontmatter to write the time into, and says so.
    await expect(page.getByRole('status').filter({ hasText: 'its frontmatter is not YAML' })).toBeVisible();
    await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
    expect(repository.writes).toEqual([]);
    await page.getByRole('textbox').first().fill('# Repaired\n');
    await save.click();
    await expect.poll(() => repository.writes.length).toBe(1);
    expect(repository.writes[0].content).toContain('created_at:');
});

const MADE = '---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# Made\n';

// Rewritten whole without the line, as a paste over the note is, it is saved with the time it had.
test('puts back the creation time a save left out', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'made.md': MADE });
    await page.goto('/note/made.md');
    await expect(page.getByRole('heading', { name: 'Made' })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await page.locator('.cm-content').fill('# Made, rewritten\n');
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect.poll(() => repository.writes.map((write) => write.content))
        .toEqual(['---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# Made, rewritten\n']);
    await expect(page.locator('.cm-content')).toContainText('created_at: 2026-10-04 14:05:12+09:00');
    // A `v-icon-btn` says it is disabled with a class alone.
    await expect(save).toHaveClass(/v-icon-btn--disabled/);
});

test('says why a note is not saved with another creation time', async ({ context, page }) => {
    const repository = await mockBackend(context, { 'made.md': MADE });
    await page.goto('/note/made.md');
    await expect(page.getByRole('heading', { name: 'Made' })).toBeVisible();
    await page.getByRole('button', { name: 'Editor and viewer' }).click();
    await page.locator('.cm-content').fill(MADE.replace('2026-10-04', '2020-01-01'));
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await save.click();
    await expect(page.getByRole('status').filter({ hasText: 'It is `2026-10-04 14:05:12+09:00`' })).toBeVisible();
    expect(repository.writes).toEqual([]);
    // Still to save, once the time is put back.
    await expect(save).not.toHaveClass(/v-icon-btn--disabled/);
    await page.locator('.cm-content').fill(MADE.replace('# Made', '# Made, edited'));
    await save.click();
    await expect.poll(() => repository.writes.map((write) => write.content)).toEqual([MADE.replace('# Made', '# Made, edited')]);
});
