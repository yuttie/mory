import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { API_URL, mockBackend, type Repository } from './backend';

const PURCHASES = `---
table:
    fields:
        day: date
        shop: [online, kiosk]
        item: { type: relation, to: item.csv, required: true }
        amount: number
---

# Purchases

Everything bought.
`;
const ITEMS = `---
table:
    key: name
    fields:
        name: text
        price: { type: number, unit: yen }
---

# Items
`;

const NOTES = {
    'log/purchases.md': PURCHASES,
    'log/purchases.csv': 'day,shop,item,amount\n2026-12-20,online,pen,1\n2026-12-21,kiosk,paper,2\n',
    'log/item.md': ITEMS,
    'log/item.csv': 'name,price\npen,120\npaper,480\n',
    'plain.csv': 'a,b\n1,2\n',
};

// The table at `path` is asked for with the rows held of it, which are other than these tests have.
const addressOf = (path: string) => new RegExp(`^${RegExp.escape(`${API_URL}v2/tables/${path}?`)}`);
const rows = (page: Page) => page.locator('.table-view tbody tr.row');
const dialog = (page: Page, title: string) => page.getByRole('dialog').filter({ hasText: title });

// The first field takes the focus only once the dialog is drawn, which closes a list opened before.
async function openAdd(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(dialog(page, 'Add to Purchases').getByLabel('day')).toBeFocused();
}

async function pickItem(page: Page, name: string): Promise<void> {
    await page.getByRole('combobox', { name: 'item' }).fill(name);
    await page.getByRole('option', { name, exact: true }).click();
}

test('shows a table under the text of its note, whichever of the two files is opened, the last row first', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/log/purchases.csv');
    await expect(rows(page)).toHaveText([/2026-12-21.*paper/, /2026-12-20.*pen/]);
    await expect(page).toHaveURL('/note/log/purchases.md');
    await expect(page.getByRole('paragraph').filter({ hasText: 'Everything bought.' })).toBeVisible();

    await page.getByRole('textbox', { name: 'Narrow the rows' }).fill('PEN');
    await expect(rows(page)).toHaveText([/pen/]);
    await expect(page.getByRole('status').filter({ hasText: 'rows' })).toHaveText('1 of 2 rows');
});

test('shows a table right after the text, whatever room a custom note CSS leaves there', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, '.mory/custom-note.css': '.rendered-content::after { content: ""; display: block; height: 100vh; }' });
    await page.goto('/note/log/purchases.md');
    await expect(rows(page).first()).toBeInViewport();
    // The room is left under a note without a table.
    await page.goto('/note/log/none.md?mode=create');
    const after = () => page.locator('.rendered-content').evaluate((element) => getComputedStyle(element, '::after').display);
    await expect.poll(after).toBe('block');
});

test('shows a CSV file no note declares as text, and gives it as text when asked', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/plain.csv');
    await expect(rows(page)).toHaveCount(1);
    await expect(page.getByRole('link', { name: 'Give them types' })).toBeVisible();
    await page.goto('/note/plain.csv?view=text');
    await expect(page.getByRole('button', { name: 'Save' }).first()).toBeAttached();
    await expect(page.locator('.table-view')).toHaveCount(0);
});

test('opens a CSV file that does not read as a table as text from there, and goes back', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(addressOf('plain.csv'), (route) => route.fulfill({ status: 409, body: 'Line 2 has 3 fields.', contentType: 'text/plain' }));
    await page.goto('/note/plain.csv');
    await expect(page.getByText('Line 2 has 3 fields.')).toBeVisible();
    await page.getByRole('link', { name: 'Open as text' }).click();
    await expect(page.locator('.cm-content')).toBeVisible();
    await expect(page.getByText('Line 2 has 3 fields.')).toBeHidden();
    await page.goBack();
    await expect(page.getByText('Line 2 has 3 fields.')).toBeVisible();
    await expect(page.locator('.cm-content')).toBeHidden();
});

test('shows a table of several files as one, and is sent only the rows of a file that changed', async ({ context, page }) => {
    const several = {
        ...NOTES,
        'log/purchases.2.csv': 'day,shop,item,amount\n2026-12-22,online,pen,3\n2026-12-23,kiosk,pen,4\n',
        'log/purchases.3.csv': 'day,shop,item,amount\n2026-12-24,online,paper,5\n',
    };
    const repository = await mockBackend(context, several);
    const answers: { holds: string[]; sent: string[] }[] = [];
    page.on('response', async (response) => {
        if (addressOf('log/purchases.csv').test(response.url()) && response.status() === 200) {
            const { files } = await response.json() as { files: { csv: string; rows?: unknown }[] };
            const holds = new URL(response.url()).searchParams.get('holds')!;
            answers.push({ holds: holds.split(',').filter((tag) => tag !== ''), sent: files.filter((file) => file.rows !== undefined).map((file) => file.csv) });
        }
    });
    await page.goto('/note/log/purchases.2.csv');
    await expect(rows(page)).toHaveText([/12-24.*paper/, /12-23/, /12-22/, /12-21/, /12-20/]);
    await expect(page).toHaveURL('/note/log/purchases.md');
    await expect.poll(() => answers).toEqual([{ holds: [], sent: ['log/purchases.csv', 'log/purchases.2.csv', 'log/purchases.3.csv'] }]);
    const tree = page.locator('.entry-tree');
    await expect(tree.getByText('Purchases')).toBeVisible();
    await expect(tree.getByText('.csv')).toHaveText(['plain.csv']);

    await rows(page).nth(2).click();
    const form = dialog(page, 'Change a row of Purchases');
    await form.getByLabel('amount').fill('30');
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(rows(page)).toHaveText([/12-24/, /12-23/, /12-22.*30/, /12-21/, /12-20/]);
    expect(repository.tableChanges[0].changes).toEqual([{ kind: 'update', row: 2, values: { amount: '30' } }]);
    expect(repository.writes).toEqual([{ path: 'log/purchases.2.csv', content: 'day,shop,item,amount\n2026-12-22,online,pen,30\n2026-12-23,kiosk,pen,4\n' }]);
    await expect.poll(() => answers.slice(1).map(({ holds, sent }) => ({ holds: holds.length, sent }))).toEqual([{ holds: 3, sent: ['log/purchases.2.csv'] }]);

    // What the browser kept says what it holds.
    await mockBackend(context, { ...several, 'log/purchases.2.csv': repository.writes[0].content, 'log/purchases.3.csv': 'day,shop,item,amount\n2026-12-25,online,paper,6\n' });
    await page.reload();
    await expect(rows(page)).toHaveText([/12-25/, /12-23/, /12-22.*30/, /12-21/, /12-20/]);
    await expect.poll(() => answers.slice(2).map(({ holds, sent }) => ({ holds: holds.length, sent }))).toEqual([{ holds: 3, sent: ['log/purchases.3.csv'] }]);
});

test('reads a table once, though one of its files is asked for before the listing is there', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'log/purchases.2.csv': 'day,shop,item,amount\n2026-12-22,online,pen,3\n' });
    let list = () => {};
    const asked = new Promise<void>((resolve) => { list = resolve; });
    await page.route(`${API_URL}v2/entries*`, async (route) => {
        await asked;
        await route.fallback();
    });
    const reads: string[] = [];
    page.on('request', (request) => {
        const path = new URL(request.url()).pathname;
        if (path.startsWith('/api/v2/tables/')) {
            reads.push(path);
        }
    });
    await page.goto('/note/log/purchases.2.csv');
    // The view is drawn, and has nothing of the table to ask for yet.
    await expect(page.locator('.v-main')).toBeVisible();
    await page.waitForTimeout(500);
    expect(reads).toEqual([]);
    list();
    await expect(rows(page)).toHaveText([/12-22/, /12-21/, /12-20/]);
    await expect(page).toHaveURL('/note/log/purchases.md');
    expect(reads).toEqual(['/api/v2/tables/log/purchases.csv']);
});

test('opens as text the one of a table\'s files that does not read', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'log/purchases.2.csv': 'day,day\n1,2\n' });
    const why = 'log/purchases.2.csv cannot be read as a table: two columns are named "day".';
    await page.route(addressOf('log/purchases.csv'), (route) => route.fulfill({ status: 409, body: why, contentType: 'text/plain' }));
    await page.goto('/note/log/purchases.md');
    await expect(page.getByText(why)).toBeVisible();
    await page.getByRole('link', { name: 'Open as text' }).click();
    await expect(page).toHaveURL('/note/log/purchases.2.csv?view=text');
    await expect(page.locator('.cm-content').getByText('day,day')).toBeVisible();
});

test('opens as text a file named in capitals, which no table is read from', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'log/OLD.CSV': 'name,price\npen,130\n' });
    await page.goto('/note/log/OLD.CSV');
    await expect(page.locator('.cm-content').getByText('pen,130')).toBeVisible();
});

test('begins each row after another with the time it is by then, unless its action sets it', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'run.md': '---\ntable:\n    fields:\n        lap: integer\n        at: { type: datetime, default: =now }\n    row_actions:\n        Lap: { set: { lap: =lap } }\n---\n\n# Runs\n',
    });
    await page.clock.install({ time: new Date('2026-12-20T00:00:00Z') });
    await page.goto('/note/run.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog').filter({ hasText: 'Add to Runs' });
    for (const lap of ['1', '2']) {
        await form.getByLabel('lap').fill(lap);
        await page.clock.fastForward('10:00');
        await form.getByRole('button', { name: 'Lap' }).click();
        await expect(form.getByText(`${lap} added`)).toBeVisible();
    }
    // One typed is of its row alone.
    await form.getByLabel('at').fill('2026-12-19T08:00:05');
    await form.getByRole('button', { name: 'Lap' }).click();
    await expect(form.getByText('3 added')).toBeVisible();
    await expect(form.getByLabel('lap')).toHaveValue('2');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect.poll(() => repository.tableChanges.length).toBe(4);
    const times = repository.tableChanges.map(({ changes: [change] }) => Date.parse((change as { values: Record<string, string> }).values.at.replace(' ', 'T')));
    expect(times[1] - times[0]).toBeGreaterThanOrEqual(600_000);
    expect(times[2]).toBeLessThan(times[0]);
    expect(times[3]).toBeGreaterThan(times[1]);
});

test('says why a row was not added, though the dialog is closed', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/table-changes`, (route) => route.fulfill({ status: 409, body: 'There is no such day.', contentType: 'text/plain' }));
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    await pickItem(page, 'pen');
    await dialog(page, 'Add to Purchases').getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByText('There is no such day.')).toBeVisible();
    await expect(rows(page)).toHaveCount(2);
    await expect(page.locator('tr.adding')).toHaveCount(0);
});

test('says that a row may have been added where no answer came', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/table-changes`, (route) => route.abort());
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    await pickItem(page, 'pen');
    await dialog(page, 'Add to Purchases').getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByText('A row may not have been added to Purchases: no answer came')).toBeVisible();
});

test('says what a row holds that its field shows as empty', async ({ context, page }) => {
    await mockBackend(context, { ...NOTES, 'log/purchases.csv': 'day,shop,item,amount\n20 Dec,online,pen,1\n' });
    await page.goto('/note/log/purchases.md');
    await rows(page).first().click();
    const form = dialog(page, 'Change a row of Purchases');
    await expect(form.getByText('The row holds “20 Dec”')).toBeVisible();
    await form.getByLabel('day').fill('2026-12-20');
    await expect(form.getByText('The row holds')).toBeHidden();
});

test('says of a row passed over for one alike added since that it was not added', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.route(`${API_URL}v2/table-changes`, (route) => route.fulfill({ json: { commit: null, version: 'v', others: [], notes: [] } }));
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    await pickItem(page, 'pen');
    await dialog(page, 'Add to Purchases').getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByText('A row was not added to Purchases: one that reads the same was added since')).toBeVisible();
});

test('keeps a number the browser cannot read from being recorded as none', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    await pickItem(page, 'pen');
    const form = dialog(page, 'Add to Purchases');
    await form.getByLabel('amount').pressSequentially('1-5');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form.getByText('This does not read as typed')).toBeVisible();
    expect(repository.tableChanges).toEqual([]);
    await form.getByLabel('amount').fill('1.5');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(rows(page).first()).toHaveText(/pen1\.5$/);
});

test('takes a datetime typed a digit at a time', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'run.md': '---\ntable:\n    fields:\n        at: datetime\n---\n\n# Runs\n',
        'run.csv': 'at\n2026-12-20 09:15:30+09:00\n',
    });
    await page.goto('/note/run.md');
    await rows(page).first().click();
    const form = dialog(page, 'Change a row of Runs');
    await expect(form.getByLabel('at')).toHaveValue(/^\d{4}-/);
    // In the month, the first of its parts here.
    await form.getByLabel('at').click({ position: { x: 24, y: 28 } });
    await page.keyboard.type('03042025', { delay: 20 });
    await expect(form.getByLabel('at')).toHaveValue(/^2025-03-04T/);
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(form).toBeHidden();
    expect(repository.tableChanges[0].changes).toMatchObject([{ kind: 'update', values: { at: expect.stringMatching(/^2025-03-04 \d\d:15:30[+-]\d\d:\d\d$/) } }]);
});

test('asks for a checkbox that must say, and adds no row until it is answered', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'pay.md': '---\ntable:\n    fields:\n        paid: { type: checkbox, required: true }\n        what: { type: text, default: }\n        home: checkbox\n        cash: { type: checkbox, required: true, default: false }\n    row_actions:\n        Next: { set: { what: =what }, edit: what }\n---\n\n# Payments\n',
    });
    await page.goto('/note/pay.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog');
    const paid = (answer: string) => form.locator('.v-chip', { hasText: answer });
    await expect(form.getByLabel('what')).toBeFocused();
    await expect(paid('Yes')).not.toHaveClass(/text-primary/);
    await expect(paid('No')).not.toHaveClass(/text-primary/);
    await expect(form.getByLabel('cash')).not.toBeChecked();

    await form.getByLabel('what').fill('rent');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form.getByText('Required')).toBeVisible();
    await paid('No').click();
    await form.getByRole('button', { name: 'Next' }).click();
    await expect(form.getByText('1 added')).toBeVisible();

    // Asked again for the next, which the action neither answers nor shows.
    await expect(paid('No')).toHaveCount(0);
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form.getByText('Required')).toBeVisible();
    await expect(paid('No')).not.toHaveClass(/text-primary/);
    await paid('Yes').click();
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form).toBeHidden();
    await expect.poll(() => repository.tableChanges.flatMap(({ changes }) => changes)).toEqual([
        { kind: 'add', values: { paid: 'false', what: 'rent', home: '', cash: 'false' } },
        { kind: 'add', values: { paid: 'true', what: 'rent', home: '', cash: 'false' } },
    ]);

    // One there already is changed as it was answered.
    await rows(page).first().click();
    await expect(paid('Yes')).toHaveClass(/text-primary/);
    await paid('No').click();
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(form).toBeHidden();
    expect(repository.tableChanges.at(-1)?.changes).toMatchObject([{ kind: 'update', values: { paid: 'false' } }]);
});

test('reads out a checkbox that must say with its name, its answer and what is wrong with it', async ({ context, page }) => {
    await mockBackend(context, { 'pay.md': '---\ntable:\n    fields:\n        what: text\n        paid: { type: checkbox, required: true }\n---\n\n# Payments\n' });
    await page.goto('/note/pay.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = dialog(page, 'Add to Payments');
    const paid = form.getByRole('group', { name: 'paid *' });
    await expect(form.getByLabel('what')).toBeFocused();
    await expect(paid.getByRole('button', { pressed: false })).toHaveText(['Yes', 'No']);

    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(paid).toHaveAccessibleDescription('Required');
    await paid.getByRole('button', { name: 'No' }).press('Space');
    await expect(paid.getByRole('button', { pressed: true })).toHaveText(['No']);
    await expect(paid.getByRole('button', { pressed: false })).toHaveText(['Yes']);
    await expect(paid).toHaveAccessibleDescription('');
});

for (const place of ['first', 'last'] as const) {
    test(`shows the question that keeps a row from being added, where it is the ${place} and out of sight`, async ({ context, page }) => {
        const numbers = ['a', 'b', 'c', 'd', 'e', 'f'].map((name) => `        ${name}: number\n`).join('');
        const paid = '        paid: { type: checkbox, required: true }\n';
        const repository = await mockBackend(context, {
            'pay.md': `---\ntable:\n    fields:\n${place === 'first' ? paid + numbers : numbers + paid}---\n\n# Payments\n`,
        });
        // As high as a phone is beside its keyboard.
        await page.setViewportSize({ width: 400, height: 420 });
        await page.goto('/note/pay.md');
        await page.getByRole('button', { name: 'Add', exact: true }).click();
        const form = dialog(page, 'Add to Payments');
        await expect(form.getByLabel('a', { exact: true })).toBeFocused();
        await form.getByLabel(place === 'first' ? 'f' : 'a', { exact: true }).fill('1');
        const no = form.getByRole('button', { name: 'No' });
        await expect(no).not.toBeInViewport();

        await form.getByRole('button', { name: 'Add', exact: true }).click();
        await expect(form.getByText('Required')).toBeInViewport({ ratio: 1 });
        await expect(no).toBeInViewport({ ratio: 1 });
        await no.click();
        await form.getByRole('button', { name: 'Add', exact: true }).click();
        await expect(form).toBeHidden();
        await expect.poll(() => repository.tableChanges.flatMap(({ changes }) => changes)).toMatchObject([{ kind: 'add', values: { paid: 'false' } }]);
    });
}

test('says what was typed to pick by and not picked, rather than add the row without it', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, 'log/purchases.md': PURCHASES.replace(', required: true', '') });
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    const form = dialog(page, 'Add to Purchases');
    const item = page.getByRole('combobox', { name: 'item' });
    await item.fill('pa');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form.getByText('“pa” was typed here')).toBeVisible();
    expect(repository.tableChanges).toEqual([]);
    await pickItem(page, 'paper');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form).toBeHidden();
    await expect(rows(page).first()).toHaveText(/paper/);
});

test('adds the row a relation names on the way', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    await page.getByRole('combobox', { name: 'item' }).fill('ruler');
    await page.getByText(/Add “ruler” to/).click();
    const nested = dialog(page, 'Add to Items').last();
    await expect(nested.getByLabel('name')).toHaveValue('ruler');
    // As a phone's keyboard leaves it, which no relation could name. The next field takes the focus only
    // once the dialog is drawn.
    await expect(nested.getByLabel('price')).toBeFocused();
    await nested.getByLabel('name').fill('ruler ');
    await nested.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByText('Add to Items')).toBeHidden();
    await dialog(page, 'Add to Purchases').getByRole('button', { name: 'Add', exact: true }).click();
    await expect(rows(page).first()).toHaveText(/ruler/);
    expect(repository.tableChanges).toMatchObject([
        { path: 'log/item.csv', changes: [{ kind: 'add', values: { name: 'ruler' } }] },
        { path: 'log/purchases.csv', changes: [{ kind: 'add', values: { item: 'ruler' } }] },
    ]);
});

test('changes and deletes a row', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/note/log/purchases.md');
    await rows(page).first().click();
    const form = dialog(page, 'Change a row of Purchases');
    await form.getByLabel('amount').fill('3');
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(rows(page).first()).toHaveText(/3/);
    expect(repository.tableChanges[0].changes).toEqual([{ kind: 'update', row: 1, values: { amount: '3' } }]);

    await rows(page).first().click();
    await form.getByRole('button', { name: 'Delete' }).click();
    await form.getByRole('button', { name: 'Delete' }).click();
    await expect(rows(page)).toHaveText([/pen/]);
});

test('gives the focus back to the row or the button a dialog was opened from', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await page.goto('/note/log/purchases.md');
    await rows(page).nth(1).focus();
    await page.keyboard.press('Enter');
    const form = dialog(page, 'Change a row of Purchases');
    await expect(form.getByLabel('amount')).toBeVisible();
    await form.getByRole('button', { name: 'Cancel' }).click();
    await expect(rows(page).nth(1)).toBeFocused();
    await openAdd(page);
    await dialog(page, 'Add to Purchases').getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page, 'Add to Purchases')).toBeHidden();
    await expect(page.getByRole('button', { name: 'Add', exact: true })).toBeFocused();
});

test('sends of a changed row only what was changed, whatever white space the rest has', async ({ context, page }) => {
    const repository = await mockBackend(context, { ...NOTES, 'log/purchases.csv': 'day,shop,item,amount\n2026-12-20, bazaar ,pen, 1\n' });
    await page.goto('/note/log/purchases.md');
    await rows(page).first().click();
    const form = dialog(page, 'Change a row of Purchases');
    await form.getByLabel('day').fill('2026-12-21');
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(form).toBeHidden();
    expect(repository.tableChanges[0].changes).toEqual([{ kind: 'update', row: 0, values: { day: '2026-12-21' } }]);
});

test('makes a table from its name and what its note says of the columns', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await page.goto('/tables');
    await expect(page.getByRole('link', { name: /Purchases/ })).toBeVisible();
    await page.getByRole('button', { name: 'New table' }).click();
    await page.getByLabel('Name').fill('log/loads');
    await page.getByRole('button', { name: 'Say its columns' }).click();
    await expect(page.locator('.cm-content')).toContainText('table:');
    await page.locator('.cm-content').press('Control+s');
    await expect.poll(() => repository.writes.map(({ path }) => path)).toEqual(['log/loads.md']);
    await expect(page.getByText('No rows yet.')).toBeVisible();
});

test('goes on scrolling with the keys once the row they began at is out of sight', async ({ context, page }) => {
    const many = Array.from({ length: 500 }, (_, i) => `2026-01-01,online,pen,${i}`);
    await mockBackend(context, { ...NOTES, 'log/purchases.csv': `day,shop,item,amount\n${many.join('\n')}\n` });
    await page.goto('/note/log/purchases.md');
    const scroller = page.locator('.table-view .scroller');
    await rows(page).first().focus();
    let before = -1;
    for (let pages = 0; pages < 5; pages += 1) {
        await page.keyboard.press('PageDown');
        await expect.poll(() => scroller.evaluate((element) => element.scrollTop)).toBeGreaterThan(before);
        // Settled, for the next to be measured from there.
        await expect.poll(async () => {
            const last = before;
            before = await scroller.evaluate((element) => element.scrollTop);
            return before === last;
        }).toBe(true);
    }
    await expect(scroller).toBeFocused();
});

test('shows the rows of a table come to from another scrolled down', async ({ context, page }) => {
    const many = (what: string, count: number) => Array.from({ length: count }, (_, i) => `2026-01-01,online,${what},${i}`).join('\n');
    await mockBackend(context, {
        ...NOTES,
        'log/purchases.md': `${PURCHASES}\n[Rentals](/log/rentals.md)\n`,
        'log/purchases.csv': `day,shop,item,amount\n${many('pen', 1000)}\n`,
        'log/rentals.md': PURCHASES.replace('# Purchases', '# Rentals'),
        'log/rentals.csv': `day,shop,item,amount\n${many('paper', 40)}\n`,
    });
    await page.goto('/note/log/purchases.md');
    const scroller = page.locator('.table-view .scroller');
    for (const coming of ['for the first time', 'again']) {
        await test.step(coming, async () => {
            await expect(rows(page).first()).toHaveText(/pen999$/);
            await scroller.evaluate((element) => element.scrollTo(0, 20_000));
            await expect(rows(page).first()).not.toHaveText(/pen999$/);
            await page.getByRole('link', { name: 'Rentals' }).first().click();
            await expect(rows(page).first()).toHaveText(/paper39$/);
            await expect(rows(page).first()).toBeInViewport();
            await page.goBack();
        });
    }
});

test('shows ten thousand rows again within 0.3 s, drawing those in sight', async ({ context, page }) => {
    const many = Array.from({ length: 10_000 }, (_, i) => `2026-01-01,online,pen,${i}`);
    await mockBackend(context, { ...NOTES, 'log/purchases.csv': `day,shop,item,amount\n${many.join('\n')}\n` });
    await page.goto('/note/log/purchases.md');
    await expect(rows(page).first()).toHaveText(/9999/);
    expect(await rows(page).count()).toBeLessThan(80);

    // From the browser's own copy: moried is not answering.
    await page.goto('/tables');
    await page.route(`${API_URL}v2/tables/**`, () => undefined);
    const link = page.getByRole('link', { name: /Purchases/ });
    await expect(link).toBeVisible();
    const took = await page.evaluate(() => new Promise<number>((resolve) => {
        const pressed = performance.now();
        new MutationObserver((_, observer) => {
            if (document.querySelector('.table-view tbody tr.row') !== null) {
                observer.disconnect();
                requestAnimationFrame(() => resolve(performance.now() - pressed));
            }
        }).observe(document.body, { childList: true, subtree: true });
        [...document.querySelectorAll<HTMLElement>('main a')].find((a) => a.textContent?.includes('Purchases'))!.click();
    }));
    test.info().annotations.push({ type: 'took', description: `${Math.round(took)} ms` });
    // The machines of CI are slower, and Firefox took 0.42 s on one.
    expect(took).toBeLessThan(process.env.CI ? 1_000 : 300);

    // Scrolled to the end, the first recorded is there.
    await page.locator('.table-view .scroller').evaluate((scroller) => scroller.scrollTo(0, scroller.scrollHeight));
    await expect(rows(page).last()).toHaveText(/onlinepen0$/);
});

for (const { note, holds, said } of [
    { note: '---\ntags: [a]\n---\n\n# Plain\n\nBy hand.\n', holds: '---\ntags: [a]\ntable:\n    fields:\n        a: integer\n---\n\n# Plain\n\nBy hand.\n', said: null },
    { note: '---\ntags: [a\n---\n\n# Plain\n\nBy hand.\n', holds: null, said: /The note could not be given the columns/ },
]) {
    test(`gives a CSV file's types to the note there is beside it, ${holds === null ? 'or says why not' : 'which keeps what it says'}`, async ({ context, page }) => {
        const repository = await mockBackend(context, { ...NOTES, 'plain.md': note });
        await page.route(addressOf('plain.csv'), (route) => route.fulfill({
            json: {
                note: null, csv: 'plain.csv', title: null, version: 'v', key: null, rows: [['1']], problems: [], problem_count: 0, views: [], actions: [], row_actions: [],
                columns: [{ name: 'a', type: 'text', required: false, declared: false }],
                suggestion: '---\ntable:\n    fields:\n        a: integer\n---\n\n# plain\n',
            },
        }));
        await page.goto('/note/plain.csv');
        await page.getByRole('link', { name: 'Give them types' }).click();
        const code = page.locator('.cm-content');
        await expect(code).toContainText('By hand.');
        if (said !== null) {
            await expect(page.getByText(said)).toBeVisible();
            await expect(code).not.toContainText('fields:');
            return;
        }
        await expect(code).toContainText('fields:');
        await code.press('Control+s');
        await expect.poll(() => repository.writes).toMatchObject([{ path: 'plain.md', content: holds }]);
    });
}

const LOADS = `---
table:
    fields:
        day: date
        depot: [south, east]
        trip: integer
        weight: { type: number, unit: kg }
        boxes: integer
        gross: { formula: =weight * boxes, unit: kg }
    views:
        Daily: { group: day, sum: gross, sort: { by: day, descending: true } }
        Southern: { where: { depot: south }, columns: [day, weight] }
        Lately: { where: { day: last 2d } }
    actions:
        South: { set: { day: =today, depot: south, trip: 1 }, edit: [weight, boxes] }
    row_actions:
        Next trip: { set: { day: =day, depot: =depot, trip: =trip + 1, weight: =weight, boxes: =boxes }, edit: [boxes] }
        Same today: { set: { day: =today, depot: =depot, trip: =trip, weight: =weight, boxes: =boxes } }
---

# Loads
`;
const SHIPPING = {
    'loads.md': LOADS,
    'loads.csv': 'day,depot,trip,weight,boxes\n2026-12-20,south,1,40,10\n2026-12-21,east,1,30,10\n2026-12-21,east,2,30,8\n2026-12-22,south,1,42.5,10\n',
};
const lastAdded = (repository: Repository) => (repository.tableChanges.at(-1)?.changes[0] as { values?: Record<string, string> } | undefined)?.values;
const headings = (page: Page) => page.locator('.table-view tbody tr.group');
const view = (page: Page, name: string) => page.locator('.table-view .v-chip', { hasText: name });

test('lists a table as its first view does, in groups with their sums, which fold', async ({ context, page }) => {
    await page.clock.setFixedTime('2026-12-22T12:00:00+09:00');
    await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await expect(headings(page)).toHaveText([/2026-12-22 \(1\).*425 kg/, /2026-12-21 \(2\).*540 kg/, /2026-12-20 \(1\).*400 kg/]);
    await expect(page.locator('thead tr.total')).toHaveText(/Total.*1365 kg/);
    await expect(rows(page)).toHaveCount(4);

    await headings(page).nth(1).getByRole('button').click();
    await expect(rows(page)).toHaveCount(2);
    await page.getByRole('button', { name: 'Fold all' }).click();
    await expect(rows(page)).toHaveCount(0);
    await page.getByRole('button', { name: 'Unfold all' }).click();
    await expect(rows(page)).toHaveCount(4);

    // Narrowed, the sums are of what is left.
    await page.getByRole('textbox', { name: 'Narrow the rows' }).fill('east 8');
    await expect(headings(page)).toHaveText([/2026-12-21 \(1\).*240 kg/]);
    await page.getByRole('textbox', { name: 'Narrow the rows' }).fill('');

    const views = page.getByRole('group', { name: 'Views' });
    await expect(views.getByRole('button', { pressed: true })).toHaveText('Daily');
    await view(page, 'Southern').click();
    await expect(views.getByRole('button', { pressed: true })).toHaveText('Southern');
    await expect(page.locator('.table-view thead th')).toHaveText(['day', 'weight']);
    await expect(rows(page)).toHaveText([/2026-12-22.*42.5 kg/, /2026-12-20.*40 kg/]);
    await expect(headings(page)).toHaveCount(0);
    await view(page, 'Lately').click();
    await expect(rows(page)).toHaveText([/2026-12-22/, /2026-12-21/, /2026-12-21/]);
    await view(page, 'All rows').click();
    await expect(rows(page)).toHaveCount(4);
});

test('begins a row with what an action gives it, and asks only for the rest', async ({ context, page }) => {
    await page.clock.setFixedTime('2026-12-26T12:00:00+09:00');
    const repository = await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await page.getByRole('button', { name: 'South', exact: true }).click();
    const added = dialog(page, 'Add to Loads');
    await expect(added.getByLabel('weight')).toBeFocused();
    await expect(added.getByLabel('day')).toHaveCount(0);
    await added.getByLabel('weight').fill('45');
    await added.getByLabel('boxes').fill('8');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect.poll(() => lastAdded(repository)).toEqual({ day: '2026-12-26', depot: 'south', trip: '1', weight: '45', boxes: '8' });

    // The next of the row before, whose number is worked out from it.
    await rows(page).filter({ hasText: '42.5 kg' }).getByRole('button', { name: 'Actions of the row' }).click();
    await page.locator('.v-menu .v-list-item', { hasText: 'Next trip' }).click();
    await expect(added.getByLabel('boxes')).toHaveValue('10');
    await expect(added.getByLabel('trip')).toHaveCount(0);
    await added.getByRole('button', { name: 'Show all fields' }).click();
    await expect(added.getByLabel('trip')).toHaveValue('2');
    // What is worked out is no field to fill in.
    await expect(added.getByLabel('gross')).toHaveCount(0);
    await added.getByLabel('boxes').fill('6');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect.poll(() => lastAdded(repository)).toEqual({ day: '2026-12-22', depot: 'south', trip: '2', weight: '42.5', boxes: '6' });
});

test('goes on from the dialog with the actions of its row, written first', async ({ context, page }) => {
    const repository = await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await rows(page).filter({ hasText: '42.5 kg' }).click();
    const form = page.getByRole('dialog');
    await expect(form.getByRole('group', { name: 'From this row' })).toBeVisible();

    // Changed, the row is saved, and the next begun from what it then holds.
    await form.getByLabel('weight').fill('50');
    await form.getByRole('group', { name: 'Save, then' }).getByRole('button', { name: 'Next trip' }).click();
    await expect(form.getByText('Add to Loads')).toBeVisible();
    expect(repository.tableChanges.map(({ changes }) => changes)).toEqual([[{ kind: 'update', row: 3, values: { weight: '50' } }]]);

    // And one after another, each a trip further, typed over what the one before was.
    for (const [trip, boxes] of [['2', '12'], ['3', '7']]) {
        await expect(form.getByLabel('boxes')).toBeFocused();
        await page.keyboard.type(boxes);
        await expect(form.getByLabel('boxes')).toHaveValue(boxes);
        await form.getByRole('group', { name: 'Add, then' }).getByRole('button', { name: 'Next trip' }).click();
        await expect(form.getByText(`${Number(trip) - 1} added`)).toBeVisible();
        expect(lastAdded(repository)).toEqual({ day: '2026-12-22', depot: 'south', trip, weight: '50', boxes });
    }
    await form.getByRole('button', { name: 'Close' }).click();
    await expect(form).toBeHidden();
    expect(repository.tableChanges).toHaveLength(3);
});

test('goes on from a row left as it is without writing it, and stays with one that is not taken', async ({ context, page }) => {
    const repository = await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await rows(page).filter({ hasText: '42.5 kg' }).click();
    const form = page.getByRole('dialog');
    await form.getByRole('button', { name: 'Next trip' }).click();
    await expect(form.getByLabel('boxes')).toHaveValue('10');
    expect(repository.tableChanges).toEqual([]);

    await page.route(`${API_URL}v2/table-changes`, (route) => route.fulfill({ status: 409, body: 'Not that one.', contentType: 'text/plain' }));
    await form.getByLabel('boxes').fill('9');
    await form.getByRole('button', { name: 'Next trip' }).click();
    await expect(form.getByText('Not that one.')).toBeVisible();
    await expect(form.getByLabel('boxes')).toHaveValue('9');
    await expect(form.getByText('added')).toHaveCount(0);
});

test('goes on at once with an action that has nothing worked out', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        ...NOTES,
        'log/purchases.md': PURCHASES.replace('---\n\n# Purchases', '    row_actions:\n        Another: { set: { day: =day, shop: =shop }, edit: [item, amount] }\n---\n\n# Purchases'),
    });
    // Held until both rows are on the screen.
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(`${API_URL}v2/table-changes`, async (route) => {
        await held;
        await route.fallback();
    });
    await page.goto('/note/log/purchases.md');
    await openAdd(page);
    const form = page.getByRole('dialog').filter({ hasText: 'Add to Purchases' });
    await form.getByLabel('day').fill('2026-12-22');
    await form.getByText('kiosk', { exact: true }).click();
    await pickItem(page, 'pen');
    await form.getByRole('button', { name: 'Another' }).click();
    await expect(form.getByText('1 added')).toBeVisible();
    await expect(form.getByLabel('day')).toHaveCount(0);
    await expect(form.getByRole('combobox', { name: 'item' })).toBeFocused();
    await pickItem(page, 'paper');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(form).toBeHidden();
    await expect(page.locator('tr.adding')).toHaveText([/paper/, /pen/]);

    release();
    await expect(rows(page)).toHaveText([/2026-12-22.*kiosk.*paper/, /2026-12-22.*kiosk.*pen/, /2026-12-21/, /2026-12-20/]);
    expect(repository.tableChanges).toHaveLength(2);
});

test('adds a row that is then named in another table, and says so once the dialog is gone', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        ...NOTES,
        'log/item.md': ITEMS.replace('---\n\n# Items', '    row_actions:\n        Buy: { into: purchases.csv, set: { item: =name, shop: online }, edit: [item, amount] }\n---\n\n# Items'),
        'log/purchases.md': PURCHASES.replace('---\n\n# Purchases', '    row_actions:\n        Another: { set: { day: =day, shop: =shop }, edit: [item, amount] }\n---\n\n# Purchases'),
    });
    await page.goto('/note/log/item.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog');
    await expect(form.getByLabel('name')).toBeFocused();
    await form.getByLabel('name').fill('ruler');
    await form.getByLabel('price').fill('70');
    await form.getByRole('button', { name: 'Buy' }).click();
    await expect(form.getByText('Add to Purchases')).toBeVisible();
    await expect(form.getByRole('combobox', { name: 'item' })).toHaveValue('ruler');
    // On from there with the actions of the table it is now of.
    await form.getByLabel('amount').fill('2');
    await form.getByRole('button', { name: 'Another' }).click();
    await expect(form.getByText('2 added')).toBeVisible();
    await expect.poll(() => repository.tableChanges.map(({ path }) => path)).toEqual(['log/item.csv', 'log/purchases.csv']);
    expect(lastAdded(repository)).toEqual({ day: '', shop: 'online', item: 'ruler', amount: '2' });

    const told = page.locator('.v-snackbar', { hasText: 'Added to Purchases' });
    await expect(told).toHaveCount(0);
    await form.getByRole('button', { name: 'Close' }).click();
    await expect(told).toBeVisible();
});

test('writes nothing where the table an action goes on to cannot be read', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        ...NOTES,
        'log/item.md': ITEMS.replace('---\n\n# Items', '    row_actions:\n        Buy: { into: purchases.csv, set: { item: =name } }\n---\n\n# Items'),
    });
    await page.route(addressOf('log/purchases.csv'), (route) => route.abort());
    await page.goto('/note/log/item.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog');
    await expect(form.getByLabel('name')).toBeFocused();
    await form.getByLabel('name').fill('ruler');
    await form.getByRole('button', { name: 'Buy' }).click();
    await expect(form.getByText('log/purchases.csv could not be read')).toBeVisible();
    await expect(form.getByLabel('name')).toHaveValue('ruler');
    expect(repository.tableChanges).toEqual([]);
});

test('adds a row to another table from one that is to be named there, and says so', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        ...NOTES,
        'log/item.md': ITEMS.replace('---\n\n# Items', '    row_actions:\n        Buy: { into: purchases.csv, set: { item: =name, shop: online }, edit: [amount] }\n---\n\n# Items'),
    });
    await page.goto('/note/log/item.md');
    await rows(page).filter({ hasText: 'paper' }).getByRole('button', { name: 'Buy' }).click();
    const added = dialog(page, 'Add to Purchases');
    await added.getByLabel('amount').fill('3');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect.poll(() => lastAdded(repository)).toEqual({ day: '', shop: 'online', item: 'paper', amount: '3' });
    const told = page.locator('.v-snackbar', { hasText: 'Added to Purchases' });
    await expect(told).toBeVisible();
    // Not once more after a dialog that added nothing.
    await rows(page).filter({ hasText: 'pen' }).getByRole('button', { name: 'Buy' }).click();
    await added.getByRole('button', { name: 'Cancel' }).click();
    await expect(added).toBeHidden();
    await expect(told).toBeHidden();

    await rows(page).filter({ hasText: 'pen' }).getByRole('button', { name: 'Buy' }).click();
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await told.getByRole('button', { name: 'Open' }).click();
    await expect(page).toHaveURL('/note/log/purchases.md');
});

test('shows a field an action passes over where what it holds is not taken', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'a.md': '---\ntable:\n    fields:\n        n: { type: number, required: true }\n        m: number\n    actions:\n        Go: { edit: [m] }\n---\n\n# A\n',
        'a.csv': 'n,m\n1,2\n',
    });
    await page.goto('/note/a.md');
    await page.getByRole('button', { name: 'Go', exact: true }).click();
    const added = dialog(page, 'Add to A');
    await added.getByLabel('m', { exact: true }).fill('5');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(added.getByText('Required')).toBeVisible();
    await added.getByLabel('n *').fill('7');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect.poll(() => lastAdded(repository)).toEqual({ n: '7', m: '5' });
});

test('stays with a row where something was typed to pick by and not picked, though it reads as it did', async ({ context, page }) => {
    await mockBackend(context, {
        ...NOTES,
        'log/purchases.md': PURCHASES.replace('---\n\n# Purchases', '    row_actions:\n        Another: { set: { day: =day, item: =item }, edit: [amount] }\n---\n\n# Purchases'),
    });
    await page.goto('/note/log/purchases.md');
    await rows(page).filter({ hasText: 'pen' }).click();
    const form = page.getByRole('dialog').filter({ hasText: 'Change a row of Purchases' });
    await page.getByRole('combobox', { name: 'item' }).fill('pa');
    await form.getByRole('button', { name: 'Another' }).click();
    await expect(form.getByText('“pa” was typed here')).toBeVisible();
    // Picked, it is saved, and the next begun from it.
    await pickItem(page, 'paper');
    await form.getByRole('group', { name: 'Save, then' }).getByRole('button', { name: 'Another' }).click();
    const next = page.getByRole('dialog').filter({ hasText: 'Add to Purchases' });
    await next.getByRole('button', { name: 'Show all fields' }).click();
    await expect(next.getByRole('combobox', { name: 'item' })).toHaveValue('paper');
});

for (const { note, what } of [
    { note: LOADS.replace('    row_actions:\n', '    row_actions:\n        Heavier: { set: { weight: =weight + 100 } }\n'), what: 'as it is by then' },
    { note: LOADS.replace(/ {8}Next trip: .*\n/, ''), what: 'no longer there, the row saved and closed' },
]) {
    test(`goes on with an action ${what}, its note changed elsewhere meanwhile`, async ({ context, page }) => {
        const repository = await mockBackend(context, SHIPPING);
        await page.goto('/note/loads.md');
        await rows(page).filter({ hasText: '42.5 kg' }).click();
        const form = page.getByRole('dialog');
        await form.getByLabel('weight').fill('50');
        await page.evaluate(([url, content]) => fetch(url, {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ Save: { content, message: 'Changed elsewhere' } }),
        }), [`${API_URL}notes/loads.md`, note]);
        await form.getByRole('button', { name: 'Next trip' }).click();
        if (note.includes('Next trip')) {
            await form.getByRole('button', { name: 'Show all fields' }).click();
            await expect(form.getByLabel('trip')).toHaveValue('2');
        }
        else {
            await expect(form).toBeHidden();
            await expect(page.getByText('The row of Loads was saved, but there is no action Next trip any more')).toBeVisible();
        }
        expect(repository.tableChanges.map(({ changes }) => changes)).toEqual([[{ kind: 'update', row: 3, values: { weight: '50' } }]]);
    });
}

test('leaves a dialog opened while the table of an action was being read', async ({ context, page }) => {
    await mockBackend(context, {
        ...NOTES,
        'log/item.md': ITEMS.replace('---\n\n# Items', '    row_actions:\n        Buy: { into: purchases.csv, set: { item: =name }, edit: [amount] }\n---\n\n# Items'),
    });
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route(addressOf('log/purchases.csv'), async (route) => {
        await held;
        await route.fallback();
    });
    await page.goto('/note/log/item.md');
    await rows(page).filter({ hasText: 'paper' }).getByRole('button', { name: 'Buy' }).click();
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog');
    await expect(form.getByLabel('name')).toBeFocused();
    await form.getByLabel('name').fill('ruler');
    const answered = page.waitForResponse(addressOf('log/purchases.csv'));
    release();
    await (await answered).finished();
    await form.getByLabel('price').fill('70');
    await expect(form.getByLabel('name')).toHaveValue('ruler');
});

test('takes an action of the row its menu was opened on, though the rows are read anew', async ({ context, page }) => {
    await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await rows(page).filter({ hasText: '42.5 kg' }).getByRole('button', { name: 'Actions of the row' }).click();
    const item = page.locator('.v-menu .v-list-item', { hasText: 'Next trip' });
    await expect(item).toBeVisible();
    // The first row is deleted on another device, which the page is told of as it is come back to.
    await page.evaluate(([url, content]) => fetch(url, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ Save: { content, message: 'Deleted elsewhere' } }),
    }), [`${API_URL}notes/loads.csv`, SHIPPING['loads.csv'].replace(/^2026-12-20.*\n/m, '')]);
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect(rows(page)).toHaveCount(3);
    await item.click();
    const added = dialog(page, 'Add to Loads');
    await added.getByRole('button', { name: 'Show all fields' }).click();
    await expect(added.getByLabel('weight')).toHaveValue('42.5');
    await expect(added.getByLabel('trip')).toHaveValue('2');
});

test('lists a row added past midnight in a view of the last days, on a page left open', async ({ context, page }) => {
    await page.clock.setFixedTime('2026-12-22T12:00:00+09:00');
    await mockBackend(context, SHIPPING);
    await page.goto('/note/loads.md');
    await view(page, 'Lately').click();
    await expect(rows(page)).toHaveText([/2026-12-22/, /2026-12-21/, /2026-12-21/]);
    await page.clock.setFixedTime('2026-12-23T12:00:00+09:00');
    await page.getByRole('button', { name: 'South', exact: true }).click();
    const added = dialog(page, 'Add to Loads');
    await expect(added.getByLabel('weight')).toBeFocused();
    await added.getByLabel('weight').fill('45');
    await added.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(rows(page)).toHaveText([/2026-12-23/, /2026-12-22/]);
});

test('goes on to a field of several values that is typed in, as to any other', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'log.md': '---\ntable:\n    fields:\n        tags: choices\n        n: number\n    row_actions:\n        Another: { set: { n: =n } }\n---\n\n# Log\n',
        'log.csv': 'tags,n\na,1\n',
    });
    await page.goto('/note/log.md');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = page.getByRole('dialog');
    for (const [added, tag] of ['b', 'c'].entries()) {
        if (added > 0) {
            await expect(form.getByText(`${added} added`)).toBeVisible();
        }
        await expect(form.getByRole('combobox', { name: 'tags' })).toBeFocused();
        await page.keyboard.type(tag);
        await form.getByRole('button', { name: 'Another' }).click();
    }
    await expect.poll(() => repository.tableChanges.map(({ changes: [change] }) => (change as { values: Record<string, string> }).values)).toEqual([{ tags: 'b', n: '' }, { tags: 'c', n: '' }]);
});

for (const [type, name] of [['choices', 'of several values'], ['{ type: relation, to: item.csv }', 'to pick by']]) {
    test(`begins in a field ${name} that an action filled in, whatever had the focus before`, async ({ context, page }) => {
        await mockBackend(context, {
            'item.md': ITEMS,
            'item.csv': 'name,price\npen,120\n',
            'log.md': `---\ntable:\n    fields:\n        what: ${type}\n        n: number\n    actions:\n        Usual: { set: { what: pen, n: 1 } }\n    row_actions:\n        Again: { set: { what: =what, n: =n } }\n---\n\n# Log\n`,
            'log.csv': 'what,n\npen,1\n',
        });
        await page.goto('/note/log.md');
        const form = page.getByRole('dialog');
        const what = form.getByRole('combobox', { name: 'what' });
        const cancel = async () => {
            await form.getByRole('button', { name: 'Cancel' }).click();
            await expect(form).toBeHidden();
        };
        await page.getByRole('button', { name: 'Add', exact: true }).click();
        await expect(what).toBeFocused();
        await cancel();
        await rows(page).first().click();
        await form.getByRole('button', { name: 'Again' }).click();
        await expect(form.getByText('Add to Log')).toBeVisible();
        await expect(what).toBeFocused();
        await cancel();
        await page.getByRole('button', { name: 'Usual' }).click();
        await expect(what).toBeFocused();
    });
}

const PRESSED_TWICE = {
    'log.md': '---\ntable:\n    fields:\n        a: text\n        b: text\n        n: number\n    row_actions:\n        Again: { set: { a: =a, n: =n } }\n        Count: { set: { a: =a, n: =n }, edit: [n] }\n---\n\n# Log\n',
    'log.csv': 'a,b,n\nx,y,1\n',
};

for (const hasTouch of [false, true]) {
    test.describe(hasTouch ? 'by touch' : 'with a mouse', () => {
        test.use({ hasTouch });

        test('adds nothing by the second press of a double one on an action', async ({ context, page }) => {
            const repository = await mockBackend(context, PRESSED_TWICE);
            await page.goto('/note/log.md');
            const form = page.getByRole('dialog');
            // Both at one place, whatever is there by the second.
            const pressTwice = async (name: string) => {
                const { x, y, width, height } = (await form.getByRole('button', { name, exact: true }).boundingBox())!;
                const [left, top] = [x + width / 2, y + height / 2];
                if (hasTouch) {
                    await page.touchscreen.tap(left, top);
                    await page.waitForTimeout(100);
                    await page.touchscreen.tap(left, top);
                }
                else {
                    await page.mouse.dblclick(left, top, { delay: 50 });
                }
            };
            // A dialog moves as it opens.
            const settled = () => page.waitForTimeout(400);
            await rows(page).first().click();
            await expect(form.getByText('From this row')).toBeVisible();
            await settled();
            await pressTwice('Again');
            await expect(form.getByLabel('b', { exact: true })).toBeFocused();
            await settled();
            expect(repository.tableChanges).toEqual([]);
            await pressTwice('Again');
            await expect(form.getByText('1 added')).toBeVisible();
            await settled();
            expect(repository.tableChanges).toHaveLength(1);
            // The dialog is less high for a single field, and something else is there.
            await pressTwice('Count');
            await expect(form.getByText('2 added')).toBeVisible();
            await expect(form.getByLabel('n', { exact: true })).toBeFocused();
            await settled();
            await expect(form.getByLabel('n', { exact: true })).toBeFocused();
            expect(repository.tableChanges).toHaveLength(2);
        });

        test('goes on at each press of an action made after another', async ({ context, page }) => {
            const repository = await mockBackend(context, PRESSED_TWICE);
            await page.goto('/note/log.md');
            await rows(page).first().click();
            const form = page.getByRole('dialog');
            const action = form.getByRole('button', { name: 'Again' });
            await expect(form.getByText('From this row')).toBeVisible();
            for (let times = 0; times < 4; times += 1) {
                await (hasTouch ? action.tap() : action.click());
                await page.waitForTimeout(600);
            }
            await action.press('Enter');
            await expect(form.getByText('4 added')).toBeVisible();
            // The first field takes the focus twice, some 50 ms apart, and would have the next key.
            await page.waitForTimeout(600);
            await action.press(' ');
            await expect(form.getByText('5 added')).toBeVisible();
            await expect.poll(() => repository.tableChanges.length).toBe(5);
        });
    });
}

test('takes nothing in the fields while an action waits for moried, and keeps the focus where it is refused', async ({ context, page }) => {
    const repository = await mockBackend(context, {
        'item.md': ITEMS,
        'item.csv': 'name,price\npen,120\n',
        'log.md': '---\ntable:\n    fields:\n        note: text\n        kind: [cut, fill]\n        item: { type: relation, to: item.csv }\n        done: checkbox\n        trip: integer\n    row_actions:\n        Next: { set: { note: =note, kind: =kind, item: =item, done: =done, trip: =trip + 1 } }\n---\n\n# Log\n',
        'log.csv': 'note,kind,item,done,trip\nx,cut,pen,true,1\n',
    });
    let answer!: () => void;
    const held = new Promise<void>((resolve) => {
        answer = resolve;
    });
    await page.route(`${API_URL}v2/table-changes`, async (route) => {
        await held;
        await route.fulfill({ status: 409, body: 'No room' });
    }, { times: 1 });
    await page.goto('/note/log.md');
    await rows(page).first().click();
    const form = page.getByRole('dialog');
    const note = form.getByLabel('note');
    const item = form.getByRole('combobox', { name: 'item' });
    const next = form.getByRole('button', { name: 'Next' });
    await note.fill('y');
    await next.click();
    await expect(next).toBeDisabled();

    await item.click();
    await expect(item).toBeFocused();
    await page.keyboard.type('paper');
    await expect(form.locator('.v-field__clearable')).toHaveCount(0);
    await form.locator('.v-chip', { hasText: 'fill' }).click();
    await form.getByLabel('done').click();
    await note.click();
    await page.keyboard.type('lost');
    await expect(note).toHaveValue('y');
    await expect(item).toHaveValue('pen');
    await expect(form.getByLabel('done')).toBeChecked();

    answer();
    await expect(form.getByText('No room')).toBeVisible();
    await expect(note).toBeFocused();
    await page.keyboard.press('End');
    await page.keyboard.type('es');
    await next.click();
    await expect(form.getByText('Add to Log')).toBeVisible();
    await expect(form.getByLabel('trip')).toHaveValue('2');
    expect(repository.tableChanges).toMatchObject([{ changes: [{ kind: 'update', values: { note: 'yes' } }] }]);
    expect(Object.keys((repository.tableChanges[0].changes[0] as { values: object }).values)).toEqual(['note']);
});

test('draws the image a cell names, larger in the form of its row, and gives the path of one not there', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    await mockBackend(context, {
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'garden/plants.csv': 'name,photo\nfern,photos/fern #1.png\nmoss,/moss.png\nreed,\n',
        'garden/photos/fern #1.png': '',
    });
    const drawing = '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect width="300" height="200" fill="green"/></svg>';
    // Registered after `mockBackend`, so it answers before the catch-all.
    await context.route(`${API_URL}files/**`, (route) => (route.request().url().startsWith(`${API_URL}files/garden/photos/fern`)
        ? route.fulfill({ body: drawing, contentType: 'image/svg+xml' })
        : route.fulfill({ status: 404 })));
    await page.goto('/note/garden/plants.md');
    const [reed, moss, fern] = [0, 1, 2].map((place) => rows(page).nth(place));
    const listed = fern.getByRole('img', { name: 'fern #1' });
    await expect(listed).toHaveJSProperty('naturalWidth', 300);
    await expect(listed).toHaveAttribute('src', new RegExp(`^${API_URL}files/garden/photos/fern%20%231\\.png\\?version=[^/?#]+$`));
    // Every row is as tall as another, or those out of sight would not be where they are taken to be.
    expect((await fern.boundingBox())!.height).toBe((await reed.boundingBox())!.height);
    await expect(moss.getByText('/moss.png')).toBeVisible();
    await expect(page.locator('.table-view tbody img')).toHaveCount(1);

    await fern.click();
    const form = dialog(page, 'Change a row of Plants');
    await expect(form.getByLabel('photo')).toHaveValue('photos/fern #1.png');
    await expect.poll(async () => (await form.getByRole('img', { name: 'fern #1' }).boundingBox())?.height).toBe(200);
    await form.getByLabel('photo').fill('photos/fern.md');
    await expect(form.getByText('The path of an image, such as a .png or a .jpg')).toBeVisible();
    await expect(form.getByRole('img', { name: 'fern' })).toHaveCount(0);
});

test('draws an image renamed since the table was kept, though the failure of its old path comes after', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    const named = (photo: string) => ({
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'garden/plants.csv': `name,photo\nfern,${photo}\n`,
        [`garden/${photo}`]: '',
    });
    const image = { body: '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"/>', contentType: 'image/svg+xml' };
    await mockBackend(context, named('fern.png'));
    await context.route(`${API_URL}files/**`, (route) => route.fulfill(image));
    await page.goto('/note/garden/plants.md');
    await expect(page.getByRole('img', { name: 'fern' })).toHaveJSProperty('naturalWidth', 300);

    await mockBackend(context, named('fern-in-shade.png'));
    let ask = () => {};
    const asked = new Promise<void>((resolve) => { ask = resolve; });
    let fail = () => {};
    const failed = new Promise<void>((resolve) => { fail = resolve; });
    await context.route(`${API_URL}files/**`, async (route) => {
        if (route.request().url().endsWith('/fern.png')) {
            ask();
            await failed;
            await route.fulfill({ status: 404 });
            return;
        }
        await route.fulfill(image);
    });
    // What the browser kept of the table, with the old path, is shown until moried answers.
    await page.route(addressOf('garden/plants.csv'), async (route) => {
        await asked;
        await route.fallback();
    });
    await page.reload();
    const renamed = page.getByRole('img', { name: 'fern-in-shade' });
    await expect(renamed).toHaveJSProperty('naturalWidth', 300);
    const answer = page.waitForResponse((response) => response.url().endsWith('/fern.png'));
    fail();
    await answer;
    // Nothing of the page says that the failure was heard.
    await page.waitForTimeout(300);
    await expect(renamed).toBeVisible();
});

test('fetches a few images at a time, and hardly any of the rows scrolled past', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    const lines = Array.from({ length: 300 }, (_, row) => `plant ${row},photos/${row}.png\n`);
    await mockBackend(context, {
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'garden/plants.csv': `name,photo\n${lines.join('')}`,
    });
    // Each image a while in coming, as one moried has to convert first is.
    const requested: string[] = [];
    let pending = 0;
    let most = 0;
    await context.route(`${API_URL}files/**`, async (route) => {
        requested.push(new URL(route.request().url()).pathname.split('/').at(-1)!);
        pending += 1;
        most = Math.max(most, pending);
        await new Promise((resolve) => setTimeout(resolve, 200));
        pending -= 1;
        await route.fulfill({ body: '<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"/>', contentType: 'image/svg+xml' });
    });
    await page.goto('/note/garden/plants.md');
    await expect(rows(page).first().getByRole('img')).toHaveJSProperty('naturalWidth', 30);
    const before = requested.length;
    const scroller = page.locator('.table-view .scroller');
    await scroller.evaluate(async (element) => {
        for (let top = 0; top < element.scrollHeight; top += 300) {
            element.scrollTop = top;
            await new Promise((resolve) => requestAnimationFrame(resolve));
        }
        element.scrollTop = element.scrollHeight;
    });
    const last = rows(page).filter({ has: page.getByText('plant 0', { exact: true }) });
    // The table may go on under the end of the window.
    await last.scrollIntoViewIfNeeded();
    await expect(last.getByRole('img')).toHaveJSProperty('naturalWidth', 30);
    expect(most).toBeLessThanOrEqual(4);
    // Those in sight at the end, and no more than a few of the 300 on the way.
    expect(requested.length - before).toBeLessThan(80);
});

test('draws an image replaced by another of its name, without the page being loaded again', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    await mockBackend(context, {
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'garden/plants.csv': 'name,photo\nfern,fern.png\n',
        'garden/fern.png': 'the first',
    });
    let width = 300;
    const asked: string[] = [];
    context.on('request', (request) => {
        if (request.serviceWorker() !== null && request.url().startsWith(`${API_URL}files/`)) {
            asked.push(request.url());
        }
    });
    await context.route(`${API_URL}files/**`, (route) =>
        route.fulfill({ body: `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="200"/>`, contentType: 'image/svg+xml' }));
    await page.goto('/note/garden/plants.md');
    const fern = page.getByRole('img', { name: 'fern' });
    await expect(fern).toHaveJSProperty('naturalWidth', 300);
    // Not again once the listing says its version.
    expect(asked).toHaveLength(1);

    // As from another device.
    width = 200;
    await page.evaluate((url) => fetch(url, { method: 'PUT', body: JSON.stringify({ Save: { content: 'the second', message: 'Elsewhere' } }) }), `${API_URL}notes/garden/fern.png`);
    // As the window does when its reader comes back to it.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect(fern).toHaveJSProperty('naturalWidth', 200);
});

test('draws the icons of a table before its photographs are converted', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    const places = Array.from({ length: 8 }, (_, place) => place);
    await mockBackend(context, {
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n        icon: image\n---\n\n# Plants\n',
        'garden/plants.csv': `name,photo,icon\n${places.map((place) => `plant ${place},photo-${place}.jpg,icon-${place}.png\n`).join('')}`,
        ...Object.fromEntries(places.map((place) => [`garden/photo-${place}.jpg`, 'x'.repeat(40_000)])),
        ...Object.fromEntries(places.map((place) => [`garden/icon-${place}.png`, 'x'])),
    });
    let convert = () => {};
    const converted = new Promise<void>((resolve) => { convert = resolve; });
    await context.route(`${API_URL}files/**`, async (route) => {
        if (route.request().url().includes('/photo-')) {
            await converted;
        }
        await route.fulfill({ body: '<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"/>', contentType: 'image/svg+xml' });
    });
    await page.goto('/note/garden/plants.md');
    for (const place of places) {
        await expect(page.getByRole('img', { name: `icon-${place}` })).toHaveJSProperty('naturalWidth', 30);
    }
    await expect(page.getByRole('img', { name: 'photo-7' })).toHaveJSProperty('naturalWidth', 0);
    convert();
    await expect(page.getByRole('img', { name: 'photo-0' })).toHaveJSProperty('naturalWidth', 30);
});

test('shows the image of a row as wide as the window, over a form that keeps what was typed', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    await mockBackend(context, {
        'pages.md': '---\ntable:\n    fields:\n        name: text\n        shot: image\n---\n\n# Pages\n',
        'pages.csv': 'name,shot\ntides,tides.png\nseals,seals.png\n',
        'tides.png': 'a whole page',
        'seals.png': 'an icon',
    });
    await context.route(`${API_URL}files/**`, (route) => {
        const size = route.request().url().includes('/tides') ? 'width="1000" height="4000"' : 'width="32" height="32"';
        return route.fulfill({ body: `<svg xmlns="http://www.w3.org/2000/svg" ${size}/>`, contentType: 'image/svg+xml' });
    });
    await page.goto('/note/pages.md');
    await rows(page).filter({ hasText: 'tides' }).click();
    const form = dialog(page, 'Change a row of Pages');
    await form.getByLabel('name').fill('high tides');
    const opener = form.getByRole('button', { name: 'tides' });
    await expect.poll(async () => (await opener.getByRole('img').boundingBox())?.height).toBe(240);
    await opener.click();
    const whole = page.locator('.whole');
    await expect.poll(async () => (await whole.getByRole('img').boundingBox())?.width).toBe(1000);
    // Longer than the window, it is read on with the keys.
    await expect(whole).toBeFocused();
    await page.keyboard.press('PageDown');
    await expect.poll(() => whole.evaluate((element) => element.scrollTop)).toBeGreaterThan(300);
    await page.keyboard.press('Escape');
    await expect(whole).toBeHidden();
    await expect(form.getByLabel('name')).toHaveValue('high tides');
    await expect(opener).toBeFocused();

    // An icon is drawn whole in the form already.
    await form.getByLabel('shot').fill('seals.png');
    await expect(form.getByRole('img', { name: 'seals' })).toHaveJSProperty('naturalWidth', 32);
    await expect(form.getByRole('button', { name: 'seals' })).toBeDisabled();
});

test('draws an image that was not there, once the table is read again and it is', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'Firefox does not route a service worker\'s own requests.');
    await mockBackend(context, {
        'garden/plants.md': '---\ntable:\n    fields:\n        name: text\n        photo: image\n---\n\n# Plants\n',
        'garden/plants.csv': 'name,photo\nfern,fern.png\n',
    });
    let status = 404;
    await context.route(`${API_URL}files/**`, (route) => (status === 200
        ? route.fulfill({ body: '<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"/>', contentType: 'image/svg+xml' })
        : route.fulfill({ status })));
    await page.goto('/note/garden/plants.md');
    await expect(rows(page).getByText('fern.png')).toBeVisible();

    // The table is read again after a change of it.
    status = 200;
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const form = dialog(page, 'Add to Plants');
    await form.getByLabel('name').fill('moss');
    await form.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(rows(page)).toHaveCount(2);
    await expect(page.getByRole('img', { name: 'fern' })).toHaveJSProperty('naturalWidth', 30);
});

const LINKS = `---
table:
    key: page
    search: [title, tags]
    fields:
        page: url
        title: text
        tags: choices
        kind: [site, paper]
    views:
        Papers: { where: { kind: paper } }
---

# Links
`;
const VISITS = `---
table:
    search: place
    fields:
        day: date
        place: text
---

# Visits
`;
const SOUGHT = {
    'links.md': LINKS,
    'links.csv': `page,title,tags,kind\n${Array.from({ length: 100 }, (_, at) => `https://example.com/${at},Page ${at},${at % 2 === 0 ? 'go' : 'google;web'},${at === 7 ? 'paper' : 'site'}\n`).join('')}`,
    'visits.md': VISITS,
    'visits.csv': 'day,place\n2026-12-20,Harbour\n2026-12-21,Mill\n2026-12-22,Harbour\n',
};

test('opens the row a link names by its key, once', async ({ context, page }) => {
    await mockBackend(context, SOUGHT);
    await page.goto(`/note/links.md?key=${encodeURIComponent('https://example.com/7')}`);
    const opened = page.getByRole('dialog');
    await expect(opened.getByLabel('title')).toHaveValue('Page 7');
    // Asked for once: loaded again, or gone Back to, the page is the table.
    await expect(page).toHaveURL('/note/links.md');
    await opened.getByRole('button', { name: 'Cancel' }).click();
    await expect(opened).toBeHidden();
    await expect(rows(page)).toHaveText([/Page 7/]);

    // One the view the table opens in does not list is opened all the same.
    await page.goto(`/note/links.md?key=${encodeURIComponent('https://example.com/50')}`);
    await expect(opened.getByLabel('title')).toHaveValue('Page 50');
});

test('leaves the row a link opened in sight and in focus, far down a long table under a long text', async ({ context, page }) => {
    await mockBackend(context, {
        'links.md': `${LINKS}\n${'A paragraph.\n\n'.repeat(80)}`,
        'links.csv': `page,title,tags,kind\n${Array.from({ length: 500 }, (_, at) => `https://example.com/${at},Page ${at},,paper\n`).join('')}`,
    });
    await page.goto(`/note/links.md?key=${encodeURIComponent('https://example.com/250')}`);
    const opened = page.getByRole('dialog');
    await expect(opened.getByLabel('title')).toHaveValue('Page 250');
    await opened.getByRole('button', { name: 'Cancel' }).click();
    await expect(opened).toBeHidden();
    const row = rows(page).filter({ hasText: 'Page 250' });
    await expect(row).toBeInViewport({ ratio: 1 });
    await expect(row).toBeFocused();
});

test('opens the row a link names by its place, wherever it is by now', async ({ context, page }) => {
    await mockBackend(context, SOUGHT);
    await page.goto('/note/visits.md?row=2&name=Harbour');
    const opened = page.getByRole('dialog');
    await expect(opened.getByLabel('day')).toHaveValue('2026-12-20');
    await page.goto('/note/visits.md?row=9&name=Harbour');
    await expect(opened.getByLabel('day')).toHaveValue('2026-12-22');
});

test('opens a row added since the browser kept the table, and says of one deleted that it is gone', async ({ context, page }) => {
    await mockBackend(context, SOUGHT);
    await page.goto('/note/visits.md');
    await expect(rows(page)).toHaveCount(3);
    await mockBackend(context, { ...SOUGHT, 'visits.csv': `${SOUGHT['visits.csv']}2026-12-23,Market\n2026-12-24,Mill\n` });
    await page.goto('/note/visits.md?row=4&name=Market');
    const opened = page.getByRole('dialog');
    await expect(opened.getByLabel('day')).toHaveValue('2026-12-23');

    // What the browser kept holds a row of that name too, elsewhere.
    await mockBackend(context, { ...SOUGHT, 'visits.csv': `${SOUGHT['visits.csv']}2026-12-23,Market\n2026-12-24,Mill\n2026-12-25,Harbour\n` });
    await page.goto('/note/visits.md?row=6&name=Harbour');
    await expect(opened.getByLabel('day')).toHaveValue('2026-12-25');

    await page.goto('/note/visits.md?row=4&name=Lighthouse');
    await expect(page.getByText('The table no longer holds the row Lighthouse')).toBeVisible();
    await expect(opened).toBeHidden();
});

test('opens a row found by the search, and says nothing of it to a reader who has gone back', async ({ context, page }) => {
    await mockBackend(context, SOUGHT);
    await context.route(`${API_URL}v2/search`, async (route) => {
        const { mode } = route.request().postDataJSON();
        const row = { table: 'visits.md', table_title: 'Visits', row: 1 };
        await route.fulfill({
            json: {
                requested_mode: mode,
                executed_modes: [mode],
                commit: 'commit',
                head: 'commit',
                lexical: { state: 'ready', indexed_commit: 'commit' },
                semantic: { state: 'disabled', indexed: 0, total: 0, failed: 0, failed_images: 0 },
                warnings: [],
                hits: [{ path: 'visits.csv', blob_id: 'blob', passage_id: 'row', mime_type: 'text/csv', title: 'Mill', snippet: '', content_kind: 'row', row, sources: ['text'], score: 1 }],
            },
        });
    });
    let answer = (): void => {};
    let isHeld = false;
    await context.route(addressOf('visits.csv'), async (route) => {
        if (isHeld) {
            await new Promise<void>((resolve) => {
                answer = resolve;
            });
        }
        await route.fallback();
    });
    await page.goto('/search?q=mill&mode=text');
    const found = page.locator('#search').getByRole('link', { name: 'Mill' });
    await found.click();
    const opened = page.getByRole('dialog');
    await expect(opened.getByLabel('day')).toHaveValue('2026-12-21');
    await opened.getByRole('button', { name: 'Cancel' }).click();
    await expect(opened).toBeHidden();
    await page.goBack();
    await expect(found).toBeVisible();
    await page.goForward();
    await expect(rows(page)).toHaveCount(3);
    await expect(opened).toBeHidden();
    await page.goBack();

    isHeld = true;
    const asked = page.waitForRequest(addressOf('visits.csv'));
    await found.click();
    await asked;
    await page.goBack();
    await expect(found).toBeVisible();
    const answered = page.waitForResponse(addressOf('visits.csv'));
    answer();
    await answered;
    // Longer than it takes to be told so, or for the dialog to be drawn.
    await page.waitForTimeout(500);
    await expect(page.getByText('no longer holds')).toBeHidden();
    await expect(opened).toBeHidden();
});

test('narrows the rows to those with a choice pressed, and lets go of it', async ({ context, page }) => {
    await mockBackend(context, SOUGHT);
    await page.goto('/note/links.md');
    await expect(rows(page)).toHaveCount(1);
    await page.getByRole('button', { name: 'All rows' }).click();
    const count = page.getByRole('status').filter({ hasText: 'row' });
    await expect(count).toHaveText('100 rows');

    // Exactly that one, where the word typed would find google too.
    await rows(page).filter({ hasText: 'Page 98' }).getByRole('button', { name: 'go' }).click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(count).toHaveText('50 of 100 rows');
    await expect(rows(page).first()).toContainText('Page 98');
    await expect(rows(page).nth(1)).toContainText('Page 96');

    await page.getByRole('button', { name: 'List the rows without go too' }).click();
    await expect(count).toHaveText('100 rows');
    await expect(page.locator('.scroller')).toBeFocused();
    // One of several in a cell, and then of another column as well.
    await rows(page).filter({ hasText: 'Page 99' }).getByRole('button', { name: 'web' }).click();
    await expect(count).toHaveText('50 of 100 rows');
    await rows(page).first().getByRole('button', { name: 'site' }).click();
    await expect(count).toHaveText('49 of 100 rows');
});

test('lets go of a long choice on a narrow screen', async ({ context, page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const long = 'The first of several words of one choice that says far more than a tag has to';
    await mockBackend(context, { ...SOUGHT, 'links.csv': `page,title,tags,kind\nhttps://example.com/1,Page 1,${long},paper\nhttps://example.com/2,Page 2,go,paper\n` });
    await page.goto('/note/links.md');
    await rows(page).getByRole('button', { name: long }).click();
    await expect(rows(page)).toHaveCount(1);
    const close = page.getByRole('button', { name: `List the rows without ${long} too` });
    await expect(close).toBeInViewport({ ratio: 1 });
    await close.click();
    await expect(rows(page)).toHaveCount(2);
});
