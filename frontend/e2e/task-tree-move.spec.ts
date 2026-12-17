import { expect, test } from '@playwright/test';
import type { BrowserContext, Locator, Page } from '@playwright/test';
import { mockBackend, uuid } from './backend';

function note(title: string, tags: string[] = []): string {
    return [
        '---',
        ...(tags.length === 0 ? [] : [`tags: [${tags.join(', ')}]`]),
        'task:',
        '  status:',
        '    kind: todo',
        '---',
        '',
        `# ${title}`,
        '',
    ].join('\n');
}

const PROJECT = uuid(1);
const PHASE = uuid(2);
const STEP = uuid(3);
// A second task with a child, beside Project at the top.
const OTHER = uuid(4);
const CHORE = uuid(5);

const NOTES = {
    [`.tasks/${PROJECT}.md`]: note('Project'),
    [`.tasks/${PROJECT}/${PHASE}.md`]: note('Phase'),
    [`.tasks/${PROJECT}/${PHASE}/${STEP}.md`]: note('Step'),
    [`.tasks/${OTHER}.md`]: note('Other'),
    [`.tasks/${OTHER}/${CHORE}.md`]: note('Chore'),
};

// The same, with a saved search finding Phase and Other: Phase listed apart from Project, with where
// it lives, and each with what is under it.
const SEARCHED = {
    ...NOTES,
    [`.tasks/${PROJECT}/${PHASE}.md`]: note('Phase', ['stage']),
    [`.tasks/${OTHER}.md`]: note('Other', ['stage']),
    '.mory/tasks.yaml': 'saved_searches:\n    - name: Stages\n      query: "#stage"\n',
};

function tree(page: Page): Locator {
    return page.locator('.task-tree-container');
}

function row(page: Page, name: string | RegExp): Locator {
    return tree(page).getByRole('treeitem', { name });
}

// The titles of the rows the tree draws, with where each task a saved search found lives.
function rows(page: Page): Locator {
    return tree(page).getByRole('treeitem').locator('.v-list-item-title');
}

// The copy of the dragged task that follows the pointer.
function copy(page: Page): Locator {
    return page.locator('.entry-tree-drag-copy');
}

// Where `locator` is drawn. Throws rather than let a missing element compare equal to another.
async function box(locator: Locator): Promise<{ x: number; y: number; width: number; height: number }> {
    const found = await locator.boundingBox();
    if (found === null) {
        throw new Error(`Not drawn: ${locator}`);
    }
    return found;
}

// Moves the pointer over the middle of `target`.
async function moveOver(page: Page, target: Locator): Promise<void> {
    const { x, y, width, height } = await box(target);
    await page.mouse.move(x + width / 2, y + height / 2, { steps: 5 });
}

async function pickUp(page: Page, task: Locator): Promise<void> {
    // A branch just opened is still growing, and its rows move with it until it stops. Not checked
    // again during the drag: Playwright's check moves its own idea of the pointer, after which Chrome
    // sends no click on release, and the click the drag has to stop is never there to stop.
    await task.click({ trial: true });
    await moveOver(page, task);
    await page.mouse.down();
    const { x, y } = await box(task);
    await page.mouse.move(x + 20, y + 30, { steps: 3 });
    await expect(copy(page)).toBeVisible();
}

// Until a branch just opened has grown to its height, it clips the rows in it: Playwright scrolls
// the branch to reach one, and as it grows it scrolls back, moving the row. A press there, on a
// chevron or on a row to pick it up, can then fall on another row than was measured, or its release
// can, as in `task-tree-filter.spec.ts` on the workflow's runner. Settled once no transition is
// under way, which Vue marks from its start, as the animation begins only a frame later, and once
// the tree's own animations are over: the search field above it holds a loader whose animation is
// only ever paused.
async function settled(page: Page): Promise<void> {
    await expect.poll(() => tree(page).locator('.entry-tree').evaluate((element) => (
        element.querySelector('[class*="enter-active"], [class*="leave-active"]') === null
        && element.getAnimations({ subtree: true }).length === 0
    )), { intervals: [50] }).toBe(true);
}

// The tree with Project and Phase open, and Other closed. Nothing is selected: a
// selected task opens the tree to itself whenever it moves, which would hide what a drop opens.
async function openTree(page: Page): Promise<void> {
    await page.goto('/tasks-next/_/descendants/status');
    for (const name of ['Project', 'Phase']) {
        await settled(page);
        await row(page, name).locator('.v-list-item__prepend button').click();
    }
    await expect(row(page, 'Step')).toBeVisible();
    await settled(page);
}

// The sidebar listing the saved search, with nothing selected, as `openTree` leaves it.
async function openSearch(page: Page): Promise<void> {
    await page.goto('/tasks-next/views/Stages/_/descendants/status');
    await expect(rows(page)).toHaveText(['Phase Project', 'Other']);
    await settled(page);
}

test('moves a task, and everything under it, under the task it is dropped on', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openTree(page);

    await pickUp(page, row(page, 'Phase'));
    await expect(copy(page)).toContainText('Phase');
    await moveOver(page, row(page, 'Other'));
    await expect(row(page, 'Other')).toHaveCSS('outline-style', 'solid');
    await page.mouse.up();

    await expect.poll(() => repository.renames).toEqual([
        { from: `.tasks/${PROJECT}/${PHASE}.md`, to: `.tasks/${OTHER}/${PHASE}.md` },
        { from: `.tasks/${PROJECT}/${PHASE}/${STEP}.md`, to: `.tasks/${OTHER}/${PHASE}/${STEP}.md` },
    ]);
    await expect(copy(page)).toHaveCount(0);
    // Other is opened to show where the task went.
    await expect(row(page, 'Other')).toHaveAttribute('aria-expanded', 'true');
    await expect(row(page, 'Phase')).toHaveAttribute('aria-level', '2');
    await expect(row(page, 'Other')).toHaveCSS('outline-style', 'none');
    expect(repository.writes).toEqual([]);
});

test('dims the tasks the dragged one cannot go under, and refuses a drop on them', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openTree(page);

    await pickUp(page, row(page, 'Phase'));
    // Itself, the task under it, and the parent it already has.
    for (const name of ['Phase', 'Step', 'Project']) {
        await expect(row(page, name)).toHaveCSS('opacity', '0.4');
    }
    await expect(row(page, 'Other')).toHaveCSS('opacity', '1');

    await moveOver(page, row(page, 'Step'));
    await expect(row(page, 'Step')).toHaveCSS('outline-style', 'none');
    await page.mouse.up();

    await expect(row(page, 'Step')).toHaveCSS('opacity', '1');
    // Long enough for a move to have been asked for, were one going to be.
    await page.waitForTimeout(300);
    expect(repository.renames).toEqual([]);
});

test('moves a task in a saved search\'s view under the task it is dropped on, in the view', async ({ context, page }) => {
    const repository = await mockBackend(context, SEARCHED);
    await openSearch(page);
    await row(page, /^Other/).locator('.v-list-item__prepend button').click();
    await expect(row(page, 'Chore')).toBeVisible();
    await settled(page);

    await pickUp(page, row(page, 'Chore'));
    await moveOver(page, row(page, /^Phase/));
    await expect(row(page, /^Phase/)).toHaveCSS('outline-style', 'solid');
    await page.mouse.up();

    await expect.poll(() => repository.renames).toEqual([
        { from: `.tasks/${OTHER}/${CHORE}.md`, to: `.tasks/${PROJECT}/${PHASE}/${CHORE}.md` },
    ]);
    // Phase is opened to show where the task went, in the view it was dropped in.
    await expect(row(page, /^Phase/)).toHaveAttribute('aria-expanded', 'true');
    await expect(row(page, 'Chore')).toHaveAttribute('aria-level', '2');
    await expect(page).toHaveURL(/\/tasks-next\/views\/Stages\/_\/descendants\/status$/);
    expect(repository.writes).toEqual([]);
});

// A task the search finds is listed at its top wherever it lives, so one dropped on another it
// finds is drawn where it was, saying where it lives now.
test('keeps a task a saved search finds at the top of its view when dropped on another it finds', async ({ context, page }) => {
    const repository = await mockBackend(context, SEARCHED);
    await openSearch(page);

    await pickUp(page, row(page, /^Other/));
    await moveOver(page, row(page, /^Phase/));
    await page.mouse.up();

    await expect.poll(() => repository.renames).toEqual([
        { from: `.tasks/${OTHER}.md`, to: `.tasks/${PROJECT}/${PHASE}/${OTHER}.md` },
        { from: `.tasks/${OTHER}/${CHORE}.md`, to: `.tasks/${PROJECT}/${PHASE}/${OTHER}/${CHORE}.md` },
    ]);
    await expect(rows(page)).toHaveText(['Phase Project', 'Other Project › Phase']);
    await expect(row(page, /^Other/)).toHaveAttribute('aria-level', '1');
});

test('selects nothing when the task is let go where it was picked up', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openTree(page);
    const url = page.url();

    await pickUp(page, row(page, 'Phase'));
    await moveOver(page, row(page, 'Phase'));
    await page.mouse.up();

    await expect(copy(page)).toHaveCount(0);
    await page.waitForTimeout(300);
    expect(page.url()).toBe(url);
    expect(repository.renames).toEqual([]);

    // The click after it is the user's own again.
    await row(page, 'Phase').click();
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${PHASE}/descendants/status$`));
});

test('picks nothing up with a press whose release went unseen', async ({ browserName, context, page }) => {
    test.skip(browserName !== 'chromium', 'CDP moves the mouse with no button held after a press.');
    const repository = await mockBackend(context, NOTES);
    await openTree(page);
    const phase = row(page, 'Phase');
    await phase.click({ trial: true });
    const client = await context.newCDPSession(page);
    const mouse = (type: string, at: { x: number; y: number }, buttons: number) => client.send('Input.dispatchMouseEvent', {
        type, ...at, buttons, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: type === 'mouseMoved' ? 0 : 1,
    });
    const middle = async (target: Locator) => {
        const { x, y, width, height } = await box(target);
        return { x: x + width / 2, y: y + height / 2 };
    };

    // Pressed, and its release taken by something else, as a menu the browser opens takes it.
    await mouse('mousePressed', await middle(phase), 1);
    const over = await middle(row(page, 'Other'));
    for (let step = 1; step <= 5; step++) {
        await mouse('mouseMoved', { x: over.x, y: over.y - 40 + step * 8 }, 0);
    }
    await expect(copy(page)).toHaveCount(0);

    // The next click is an ordinary click, which selects the task.
    await mouse('mousePressed', over, 1);
    await mouse('mouseReleased', over, 0);
    await expect(page).toHaveURL(new RegExp(`/tasks-next/${OTHER}/descendants/status$`));
    expect(repository.renames).toEqual([]);
});

test('puts the task back when Escape is pressed during the drag', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openTree(page);

    await pickUp(page, row(page, 'Phase'));
    await moveOver(page, row(page, 'Other'));
    await page.keyboard.press('Escape');
    await expect(copy(page)).toHaveCount(0);
    await expect(row(page, 'Other')).toHaveCSS('outline-style', 'none');
    await page.mouse.up();

    await page.waitForTimeout(300);
    expect(repository.renames).toEqual([]);
});

test('keeps the keys from acting during the drag, Escape aside', async ({ context, page }) => {
    const repository = await mockBackend(context, NOTES);
    await openTree(page);
    const url = page.url();

    await pickUp(page, row(page, 'Phase'));
    await moveOver(page, row(page, 'Other'));
    // The press focused Phase's row, a link, which Enter would open.
    await page.keyboard.press('Enter');
    await page.waitForTimeout(300);
    expect(page.url()).toBe(url);
    await expect(copy(page)).toBeVisible();
    await page.mouse.up();

    await expect.poll(() => repository.renames[0]?.to).toBe(`.tasks/${OTHER}/${PHASE}.md`);
});

test('keeps the tasks a dragged one passes over from answering the pointer', async ({ context, page }) => {
    await mockBackend(context, NOTES);
    await openTree(page);
    const other = row(page, 'Other');
    const add = other.getByRole('button', { name: 'Add child task', includeHidden: true });
    // The hover shade is the row's overlay, shown by its opacity.
    const shade = () => other.evaluate((element) => getComputedStyle(element.querySelector(':scope > .v-list-item__overlay')!).opacity);
    const resting = await shade();

    // At rest a row answers the pointer, which is what a drag must not look like.
    await other.hover();
    await expect(other).toHaveCSS('cursor', 'pointer');
    await expect.poll(shade).not.toBe(resting);
    await expect(add).toBeVisible();
    await page.mouse.move(0, 0);

    await pickUp(page, row(page, 'Phase'));
    await moveOver(page, other);
    await expect(other).not.toHaveCSS('cursor', 'pointer');
    await expect.poll(shade).toBe(resting);
    expect(await add.evaluate((element) => getComputedStyle(element).visibility)).toBe('hidden');
    await page.mouse.up();
});

test('scrolls the tree while the task is held near its edge, to a task out of sight', async ({ context, page }) => {
    // Enough tasks under Project for Other, the last row, to be out of sight below them.
    const items = Object.fromEntries(Array.from({ length: 40 }, (_, n) => [`.tasks/${PROJECT}/${uuid(100 + n)}.md`, note(`Item ${n}`)]));
    const repository = await mockBackend(context, { ...NOTES, ...items });
    await openTree(page);
    const scroller = tree(page).locator('.entry-tree');
    const scrolled = () => scroller.evaluate((element) => element.scrollTop);
    await expect(row(page, 'Other')).not.toBeInViewport();

    await pickUp(page, row(page, 'Phase'));
    const area = await box(scroller);
    // Held in the middle, the tree stays put.
    await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2, { steps: 3 });
    await page.waitForTimeout(300);
    expect(await scrolled()).toBe(0);

    // Near the bottom, it scrolls down to its end, which brings Other under the pointer.
    const bottom = () => page.mouse.move(area.x + area.width / 2, area.y + area.height - 12, { steps: 3 });
    const atEnd = () => scroller.evaluate((element) => element.scrollTop + element.clientHeight >= element.scrollHeight - 1);
    await bottom();
    await expect.poll(atEnd).toBe(true);
    const end = await scrolled();

    // Near the top, it scrolls back up.
    await page.mouse.move(area.x + area.width / 2, area.y + 12, { steps: 3 });
    await expect.poll(scrolled).toBeLessThan(end - 100);

    await bottom();
    await expect.poll(atEnd).toBe(true);
    await expect(row(page, 'Other')).toHaveCSS('outline-style', 'solid');

    // Let go without moving: the row the tree scrolled under the pointer is where it goes.
    await page.mouse.up();
    await expect.poll(() => repository.renames.map(({ from }) => from)).toEqual([
        `.tasks/${PROJECT}/${PHASE}.md`,
        `.tasks/${PROJECT}/${PHASE}/${STEP}.md`,
    ]);
    expect(repository.renames[0].to).toBe(`.tasks/${OTHER}/${PHASE}.md`);
    // The task and its subtask in one move, which moried commits as one.
    expect(repository.moves).toHaveLength(1);
});

test('drops the task on the row a wheel brings under the pointer', async ({ context, page }) => {
    const items = Object.fromEntries(Array.from({ length: 40 }, (_, n) => [`.tasks/${PROJECT}/${uuid(100 + n)}.md`, note(`Item ${n}`)]));
    const repository = await mockBackend(context, { ...NOTES, ...items });
    await openTree(page);

    await pickUp(page, row(page, 'Phase'));
    const item = tree(page).getByRole('treeitem', { name: 'Item 10', exact: true });
    await moveOver(page, item);
    await expect(item).toHaveCSS('outline-style', 'solid');
    const { x, y, width, height } = await box(item);
    await page.mouse.wheel(0, 200);
    await expect.poll(() => tree(page).locator('.entry-tree').evaluate((element) => element.scrollTop)).toBe(200);

    // The row now under the pointer, which has not moved.
    const under = await page.evaluate(({ px, py }) => document.elementFromPoint(px, py)?.closest<HTMLElement>('[data-tree-id]')?.dataset.treeId, { px: x + width / 2, py: y + height / 2 });
    expect(under).not.toBe(uuid(110));
    await expect(item).toHaveCSS('outline-style', 'none');
    await page.mouse.up();
    await expect.poll(() => repository.renames[0]?.to).toBe(`.tasks/${PROJECT}/${under}/${PHASE}.md`);
});

test.describe('with a pen', () => {
    // A pen pressed and moved by CDP, which can say the mouse it moves is a pen.
    async function pen(context: BrowserContext, page: Page, at: Locator) {
        const client = await context.newCDPSession(page);
        const send = (type: string, point: { x: number; y: number }) => client.send('Input.dispatchMouseEvent', {
            type,
            ...point,
            pointerType: 'pen',
            button: type === 'mouseMoved' ? 'none' : 'left',
            buttons: type === 'mouseReleased' ? 0 : 1,
            clickCount: type === 'mouseMoved' ? 0 : 1,
        });
        const start = await box(at);
        let point = { x: start.x + start.width / 2, y: start.y + start.height / 2 };
        await send('mousePressed', point);
        return {
            async moveOver(target: Locator) {
                const found = await box(target);
                const to = { x: found.x + found.width / 2, y: found.y + found.height / 2 };
                for (let step = 1; step <= 5; step++) {
                    await send('mouseMoved', { x: point.x + (to.x - point.x) * step / 5, y: point.y + (to.y - point.y) * step / 5 });
                }
                point = to;
            },
            async lift() {
                await send('mouseReleased', point);
            },
        };
    }

    test('picks a task up with a long press, as a finger does', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies pen input in Chromium.');
        const repository = await mockBackend(context, NOTES);
        await openTree(page);
        await row(page, 'Phase').click({ trial: true });

        const held = await pen(context, page, row(page, 'Phase'));
        await page.waitForTimeout(600);
        await expect(copy(page)).toBeVisible();
        await held.moveOver(row(page, 'Other'));
        await held.lift();

        await expect.poll(() => repository.renames[0]?.to).toBe(`.tasks/${OTHER}/${PHASE}.md`);
    });

    // A pen on a touch screen scrolls what it moves over, as a finger does.
    test('picks nothing up with a pen that moves at once', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies pen input in Chromium.');
        const repository = await mockBackend(context, NOTES);
        await openTree(page);
        await row(page, 'Phase').click({ trial: true });

        const swiping = await pen(context, page, row(page, 'Phase'));
        await swiping.moveOver(row(page, 'Other'));
        await page.waitForTimeout(700);
        await expect(copy(page)).toHaveCount(0);
        await swiping.lift();

        await page.waitForTimeout(300);
        expect(repository.renames).toEqual([]);
    });
});

test.describe('on a touch screen', () => {
    test.use({ hasTouch: true });

    // A finger on the page, moved by CDP: Playwright's own touch input only taps.
    async function finger(context: BrowserContext, page: Page, at: Locator) {
        const client = await context.newCDPSession(page);
        const start = await box(at);
        let x = start.x + start.width / 2;
        let y = start.y + start.height / 2;
        await client.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
        return {
            async moveTo(point: { x: number; y: number }) {
                for (let step = 1; step <= 5; step++) {
                    await client.send('Input.dispatchTouchEvent', {
                        type: 'touchMove',
                        touchPoints: [{ x: x + (point.x - x) * step / 5, y: y + (point.y - y) * step / 5 }],
                    });
                }
                ({ x, y } = point);
            },
            async moveOver(target: Locator) {
                const found = await box(target);
                await this.moveTo({ x: found.x + found.width / 2, y: found.y + found.height / 2 });
            },
            async lift() {
                await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
            },
        };
    }

    test('picks a task up with a long press, and moves it where it is let go', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies real touch movement in Chromium.');
        const repository = await mockBackend(context, NOTES);
        await openTree(page);
        const phase = row(page, 'Phase');
        await phase.click({ trial: true });

        const held = await finger(context, page, phase);
        // A short press is still a tap.
        await page.waitForTimeout(200);
        await expect(copy(page)).toHaveCount(0);
        // A long press is not the link's menu, which would take the touch over.
        const prevented = await phase.evaluate((element) => !element.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
        expect(prevented).toBe(true);
        await page.waitForTimeout(400);
        // Picked up where the finger rests, before it moves, and drawn above the finger, which would
        // hide it below.
        await expect(copy(page)).toBeVisible();
        await expect(copy(page)).toBeInViewport();
        const pressed = await box(phase);
        const drawn = await box(copy(page));
        expect(drawn.y + drawn.height).toBeLessThan(pressed.y + pressed.height / 2);

        await held.moveOver(row(page, 'Other'));
        await expect(row(page, 'Other')).toHaveCSS('outline-style', 'solid');
        await held.lift();

        await expect.poll(() => repository.renames.map(({ from }) => from)).toEqual([
            `.tasks/${PROJECT}/${PHASE}.md`,
            `.tasks/${PROJECT}/${PHASE}/${STEP}.md`,
        ]);
    });

    test('still selects a task with a tap', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies real touch movement in Chromium.');
        const repository = await mockBackend(context, NOTES);
        await openTree(page);
        const phase = row(page, 'Phase');
        await phase.click({ trial: true });

        const tapping = await finger(context, page, phase);
        await page.waitForTimeout(100);
        await tapping.lift();

        await expect(page).toHaveURL(new RegExp(`/tasks-next/${PHASE}/descendants/status$`));
        await expect(copy(page)).toHaveCount(0);
        expect(repository.renames).toEqual([]);
    });

    test('picks nothing up with a finger that moves at once, which is scrolling', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies real touch movement in Chromium.');
        const repository = await mockBackend(context, NOTES);
        await openTree(page);
        const phase = row(page, 'Phase');
        await phase.click({ trial: true });
        const url = page.url();

        const swiping = await finger(context, page, phase);
        const { x, y } = await box(phase);
        await swiping.moveTo({ x: x + 40, y: y + 40 });
        await page.waitForTimeout(700);
        await expect(copy(page)).toHaveCount(0);
        await swiping.moveOver(row(page, 'Other'));
        await swiping.lift();

        await expect(row(page, 'Other')).toHaveCSS('outline-style', 'none');
        await page.waitForTimeout(300);
        expect(repository.renames).toEqual([]);
        expect(page.url()).toBe(url);
    });

    test('keeps the tree from scrolling under a task being dragged', async ({ browserName, context, page }) => {
        test.skip(browserName !== 'chromium', 'CDP supplies real touch movement in Chromium.');
        // Enough tasks under Project for the tree to scroll.
        const items = Object.fromEntries(Array.from({ length: 40 }, (_, n) => [`.tasks/${PROJECT}/${uuid(100 + n)}.md`, note(`Item ${n}`)]));
        await mockBackend(context, { ...NOTES, ...items });
        await openTree(page);
        const scroller = tree(page).locator('.entry-tree');
        expect(await scroller.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(true);
        const item = tree(page).getByRole('treeitem', { name: 'Item 10', exact: true });
        await item.click({ trial: true });
        expect(await scroller.evaluate((element) => element.scrollTop)).toBe(0);

        const held = await finger(context, page, item);
        await page.waitForTimeout(600);
        await expect(copy(page)).toBeVisible();
        // Up the middle of the tree, away from either edge: a finger moving up scrolls what is
        // under it down.
        const { x, y } = await box(item);
        await held.moveTo({ x: x + 40, y: y - 150 });
        await expect(copy(page)).toBeVisible();
        expect(await scroller.evaluate((element) => element.scrollTop)).toBe(0);
        await held.lift();
    });
});
