<!-- The rows of a table: as the view chosen says, or the last recorded first, narrowed by what is typed
     and put in the order of a column pressed. Only the rows in sight are drawn, so a table of thousands
     is as quick as one of ten. -->
<template>
    <section
        class="table-view"
        v-bind:aria-label="`Table ${held.table?.title ?? csv}`"
    >
        <div class="bar">
            <v-btn
                color="primary"
                variant="flat"
                v-bind:prepend-icon="mdiPlus"
                v-bind:disabled="held.table === null"
                v-on:click="edit(null)"
            >
                Add
            </v-btn>
            <v-btn
                v-for="action of held.table?.actions ?? []"
                v-bind:key="action.name"
                variant="tonal"
                v-bind:prepend-icon="mdiPlus"
                v-on:click="take(action, null)"
            >
                {{ action.name }}
            </v-btn>
            <v-text-field
                v-model="query"
                v-bind:prepend-inner-icon="mdiMagnify"
                placeholder="Narrow the rows"
                aria-label="Narrow the rows"
                density="compact"
                variant="outlined"
                clearable
                hide-details
                class="search"
            />
            <v-chip
                v-for="{ column, value } of narrowed"
                v-bind:key="`${column} ${value}`"
                size="small"
                closable
                class="narrowed"
                v-bind:close-label="`List the rows without ${value} too`"
                v-on:click:close="widenFrom(column, value)"
            >
                <span class="text-truncate">{{ column }}: {{ value }}</span>
            </v-chip>
            <span
                v-if="held.table !== null"
                class="text-caption text-medium-emphasis"
                role="status"
            >{{ countText }}</span>
        </div>
        <div
            v-if="held.table !== null && held.table.views.length > 0"
            class="views"
        >
            <v-chip-group
                v-model="viewName"
                mandatory
                role="group"
                aria-label="Views"
            >
                <v-chip
                    v-for="name of [...held.table.views.map((one) => one.name), ALL_ROWS]"
                    v-bind:key="name"
                    v-bind:value="name"
                    role="button"
                    v-bind:aria-pressed="name === viewName"
                    v-bind:color="name === viewName ? 'primary' : undefined"
                    v-bind:variant="name === viewName ? 'flat' : 'outlined'"
                    size="small"
                >
                    {{ name === ALL_ROWS ? 'All rows' : name }}
                </v-chip>
            </v-chip-group>
            <v-btn
                v-if="groups.length > 1"
                variant="text"
                size="small"
                v-bind:prepend-icon="isAllFolded ? mdiUnfoldMoreHorizontal : mdiUnfoldLessHorizontal"
                v-on:click="folded = new Set(isAllFolded ? [] : groups.map((group) => group.value))"
            >
                {{ isAllFolded ? 'Unfold all' : 'Fold all' }}
            </v-btn>
        </div>
        <v-alert
            v-if="held.error !== null"
            type="error"
            variant="tonal"
            density="compact"
            class="mb-2"
        >
            {{ held.error }}
            <template
                v-if="held.table === null"
                #append
            >
                <v-btn
                    size="small"
                    v-bind:to="{ name: 'Note', params: { path: unread.split('/') }, query: { view: 'text' } }"
                >
                    Open as text
                </v-btn>
            </template>
        </v-alert>
        <v-alert
            v-if="held.table?.note === null"
            type="info"
            variant="tonal"
            density="compact"
            class="mb-2"
        >
            No note says what these columns hold, so each is taken as text.
            <template #append>
                <v-btn
                    size="small"
                    v-bind:to="{ name: 'Note', params: { path: csv.replace(/\.csv$/, '.md').split('/') }, query: { mode: 'create', table: csv } }"
                >
                    Give them types
                </v-btn>
            </template>
        </v-alert>
        <v-alert
            v-if="problems.length > 0"
            type="warning"
            variant="tonal"
            density="compact"
            class="mb-2"
        >
            <details>
                <summary>{{ problemsText }}</summary>
                <ul class="ps-4">
                    <li
                        v-for="(problem, index) of problems.slice(0, 50)"
                        v-bind:key="index"
                    >
                        <button
                            v-if="problem.row !== undefined"
                            type="button"
                            class="to-row"
                            v-on:click="edit(problem.row)"
                        >
                            Row {{ problem.row + 1 }}{{ problem.column === undefined ? '' : `, ${problem.column}` }}
                        </button>
                        {{ problem.message }}
                    </li>
                </ul>
            </details>
        </v-alert>
        <v-progress-linear
            v-if="held.table === null && held.error === null && !held.missing"
            indeterminate
        />
        <p
            v-if="held.table === null && held.missing"
            class="text-medium-emphasis"
        >
            There is no table here: neither {{ csv }} nor a note that declares it.
        </p>
        <div
            v-if="held.table !== null"
            ref="scroller"
            class="scroller"
            tabindex="0"
            v-on:scroll.passive="onScroll"
        >
            <table
                v-bind:style="{ width: `${tableWidth}px` }"
                v-bind:aria-rowcount="items.length + held.adding.length + headerRows"
            >
                <colgroup>
                    <col
                        v-if="hasRowActions"
                        v-bind:style="{ width: `${ACTIONS_WIDTH}px` }"
                    >
                    <col
                        v-for="(width, index) of widths"
                        v-bind:key="index"
                        v-bind:style="{ width: `${width}px` }"
                    >
                </colgroup>
                <thead>
                    <tr>
                        <td
                            v-if="hasRowActions"
                            class="actions"
                        />
                        <th
                            v-for="{ column, at: index } of visible"
                            v-bind:key="column.name"
                            v-bind:aria-sort="shownOrdering?.column !== index ? undefined : shownOrdering.descending ? 'descending' : 'ascending'"
                            v-bind:class="{ number: isNumeric(column) }"
                        >
                            <button
                                type="button"
                                v-bind:title="column.name"
                                v-on:click="orderBy(index)"
                            >
                                {{ column.name }}<v-icon
                                    v-if="shownOrdering?.column === index"
                                    size="small"
                                >
                                    {{ shownOrdering.descending ? mdiArrowDown : mdiArrowUp }}
                                </v-icon>
                            </button>
                        </th>
                    </tr>
                    <tr
                        v-if="hasTotals"
                        class="total"
                    >
                        <td
                            v-if="hasRowActions"
                            class="actions"
                        />
                        <td
                            v-for="cell of summaryCells('Total', totals)"
                            v-bind:key="cell.at"
                            v-bind:colspan="cell.span"
                            v-bind:class="{ number: cell.isSum }"
                            v-bind:title="cell.text"
                        >
                            <span v-bind:class="{ held: !cell.isSum }">{{ cell.text }}</span>
                        </td>
                    </tr>
                </thead>
                <tbody>
                    <!-- Sent, and not yet written: not to be changed until it is. -->
                    <tr
                        v-for="(row, index) of [...held.adding].reverse()"
                        v-bind:key="`adding-${held.adding.length - index}`"
                        class="adding"
                    >
                        <td
                            v-if="hasRowActions"
                            class="actions"
                        />
                        <td
                            v-for="{ column } of visible"
                            v-bind:key="column.name"
                            v-bind:class="{ number: isNumeric(column) }"
                        >
                            <TableImage
                                v-if="column.type === 'image' && (row[column.name] ?? '') !== ''"
                                class="image"
                                v-bind:path="row[column.name]"
                                v-bind:note="holder"
                                v-bind:table="held.table"
                            >
                                {{ row[column.name] }}
                            </TableImage>
                            <template v-else>
                                {{ cellText(column, row[column.name] ?? '') }}
                            </template>
                        </td>
                    </tr>
                    <tr
                        v-if="first > 0"
                        aria-hidden="true"
                        v-bind:style="{ height: `${first * ROW_HEIGHT}px` }"
                    />
                    <template
                        v-for="({ place, group }, index) of items.slice(first, last)"
                        v-bind:key="place ?? `group-${group!.value}`"
                    >
                        <tr
                            v-if="place === undefined"
                            v-bind:aria-rowindex="held.adding.length + first + index + headerRows + 1"
                            class="group"
                        >
                            <td
                                v-if="hasRowActions"
                                class="actions"
                            />
                            <td
                                v-for="cell of summaryCells(groupText(group!), group!.sums)"
                                v-bind:key="cell.at"
                                v-bind:colspan="cell.span"
                                v-bind:class="{ number: cell.isSum }"
                                v-bind:title="cell.text"
                            >
                                <button
                                    v-if="!cell.isSum && cell.at === 0"
                                    type="button"
                                    class="fold held"
                                    v-bind:aria-expanded="!folded.has(group!.value)"
                                    v-on:click="fold(group!.value)"
                                >
                                    <v-icon size="small">
                                        {{ folded.has(group!.value) ? mdiChevronRight : mdiChevronDown }}
                                    </v-icon>{{ cell.text }}
                                </button>
                                <template v-else>
                                    {{ cell.text }}
                                </template>
                            </td>
                        </tr>
                        <tr
                            v-else
                            v-bind:aria-rowindex="held.adding.length + first + index + headerRows + 1"
                            class="row"
                            tabindex="0"
                            v-on:click="onRowClick($event, place)"
                            v-on:keydown.enter.self="edit(place)"
                        >
                            <td
                                v-if="hasRowActions"
                                class="actions"
                            >
                                <v-btn
                                    v-bind:icon="held.table.row_actions.length === 1 ? mdiPlus : mdiDotsVertical"
                                    v-bind:aria-label="held.table.row_actions.length === 1 ? held.table.row_actions[0].name : 'Actions of the row'"
                                    v-bind:title="held.table.row_actions.length === 1 ? held.table.row_actions[0].name : undefined"
                                    variant="text"
                                    size="x-small"
                                    v-on:click.stop="onRowActions($event, place)"
                                />
                            </td>
                            <td
                                v-for="{ column, at } of visible"
                                v-bind:key="column.name"
                                v-bind:class="{ number: isNumeric(column), faulty: faults.has(`${place} ${column.name}`) }"
                                v-bind:title="faults.get(`${place} ${column.name}`)"
                            >
                                <template v-if="held.table.rows[place][at] === ''" />
                                <v-icon
                                    v-else-if="column.type === 'checkbox' && held.table.rows[place][at] === 'true'"
                                    size="small"
                                    aria-label="Yes"
                                >
                                    {{ mdiCheck }}
                                </v-icon>
                                <a
                                    v-else-if="column.type === 'url' && /^https?:/i.test(held.table.rows[place][at])"
                                    v-bind:href="held.table.rows[place][at]"
                                    target="_blank"
                                    rel="noopener noreferrer"
                                >{{ held.table.rows[place][at] }}</a>
                                <router-link
                                    v-else-if="column.type === 'note' && noteAt(held.table.rows[place][at]) !== null"
                                    v-bind:to="noteAt(held.table.rows[place][at])!"
                                >
                                    {{ held.table.rows[place][at].replace(/^.*\//, '').replace(/\.md$/, '') }}
                                </router-link>
                                <TableImage
                                    v-else-if="column.type === 'image'"
                                    class="image"
                                    v-bind:path="held.table.rows[place][at]"
                                    v-bind:note="holder"
                                    v-bind:table="held.table"
                                >
                                    {{ held.table.rows[place][at] }}
                                </TableImage>
                                <template v-else-if="column.type === 'choice' || column.type === 'choices'">
                                    <button
                                        v-for="choice of column.type === 'choice' ? [held.table.rows[place][at]] : choicesOf(held.table.rows[place][at])"
                                        v-bind:key="choice"
                                        type="button"
                                        class="choice"
                                        v-bind:title="`Only the rows with ${choice}`"
                                        v-on:click.stop="narrowTo(column.name, choice)"
                                    >
                                        {{ choice }}
                                    </button>
                                </template>
                                <template v-else>
                                    {{ cellText(column, held.table.rows[place][at]) }}
                                </template>
                            </td>
                        </tr>
                    </template>
                    <tr
                        v-if="last < items.length"
                        aria-hidden="true"
                        v-bind:style="{ height: `${(items.length - last) * ROW_HEIGHT}px` }"
                    />
                </tbody>
            </table>
            <p
                v-if="places.length === 0 && held.adding.length === 0"
                class="text-medium-emphasis pa-4"
            >
                {{ held.table.rows.length === 0 ? 'No rows yet.' : (query ?? '') === '' && narrowed.length === 0 ? 'No row is of this view.' : 'No row holds that.' }}
            </p>
        </div>
        <!-- One for all the rows, beside the button pressed. -->
        <v-menu
            v-model="menuIsOpen"
            v-bind:target="menuTarget ?? undefined"
        >
            <v-list density="compact">
                <v-list-item
                    v-for="action of menuTable?.row_actions ?? []"
                    v-bind:key="action.name"
                    v-bind:title="action.name"
                    v-on:click="takeOfRow(action, menuPlace, menuTable!)"
                />
            </v-list>
        </v-menu>
        <TableRowDialog
            v-model="dialogIsOpen"
            v-bind:csv="into"
            v-bind:row="editing"
            v-bind:begun="begun ?? undefined"
            v-on:note="openNote"
            v-on:added="onAdded"
            v-on:next="begin"
        />
        <!-- A row added to this table is seen in it; one added to another is not. -->
        <v-snackbar
            v-model="isTold"
            timeout="5000"
        >
            Added to {{ addedElsewhere.title }}
            <template #actions>
                <v-btn
                    variant="text"
                    v-on:click="openTable(addedElsewhere.csv)"
                >
                    Open
                </v-btn>
            </template>
        </v-snackbar>
    </section>
</template>

<script lang="ts" setup>
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';
import { useRouter, type RouteLocationRaw } from 'vue-router';

import {
    mdiArrowDown, mdiArrowUp, mdiCheck, mdiChevronDown, mdiChevronRight, mdiDotsVertical, mdiMagnify, mdiPlus,
    mdiUnfoldLessHorizontal, mdiUnfoldMoreHorizontal,
} from '@mdi/js';

import TableImage from '@/components/TableImage.vue';
import TableRowDialog from '@/components/TableRowDialog.vue';
import { routeForMime } from '@/file-route';
import { namedFile } from '@/note-links';
import { presentIn } from '@/present';
import { useAppStore } from '@/stores/app';
import { useFilesStore } from '@/stores/files';
import { useTablesStore } from '@/stores/tables';
import { useZoneStore } from '@/stores/zone';
import {
    type BegunRow, type Ordering, type Table, type TableAction, type TableColumn, type TableGroup,
    type SoughtRow,
    begunBy, choicesOf, csvPathOf, datetimeText, groupsOf, isNumeric, matching, placeSought, placesOf, shownText, sumsOf, widthsOf,
} from '@/tables';

const props = defineProps<{
    /// The table's note or its CSV file.
    path: string;
    /// The row to open, once the table is read.
    sought?: SoughtRow;
}>();
const emit = defineEmits<{
    /// The row sought is open, or the reader told that it is gone.
    answered: [];
}>();

const router = useRouter();
const files = useFilesStore();
const tables = useTablesStore();
const zones = useZoneStore();
const appStore = useAppStore();

// Each row is as tall as this, which is what says where the ones not drawn would be.
const ROW_HEIGHT = 34;
// Drawn above and below those in sight, for a scroll to find them there.
const MARGIN = 12;
const ACTIONS_WIDTH = 36;
// No view is named so, as a name of white space alone is refused.
const ALL_ROWS = ' ';

const csv = computed(() => csvPathOf(props.path));
const held = computed(() => tables.of(csv.value));
// What the paths its cells hold are from the directory of.
const holder = computed(() => held.value.table?.note ?? csv.value);
// The file that does not read, of those the table is in: moried begins by naming it.
const unread = computed(() => files.entries.find((entry) => entry.path.endsWith('.csv') && held.value.error?.startsWith(`${entry.path} `))?.path ?? csv.value);
const query = ref<string | null>('');
// The choices the rows are narrowed to, each pressed in a row: exactly those, where a word typed finds
// every one it is part of.
const narrowed = ref<{ column: string; value: string }[]>([]);
const ordering = ref<Ordering | null>(null);
const scroller = ref<HTMLElement | null>(null);
const scrollTop = ref(0);
const height = ref(600);
const dialogIsOpen = ref(false);
const editing = ref<number | null>(null);
// What the dialog's row was begun with by an action, and the table it goes to.
const begun = ref<BegunRow | null>(null);
const into = ref('');
const menuIsOpen = ref(false);
const menuTarget = ref<HTMLElement | null>(null);
// The row the menu is of, with the table as it was then: read again meanwhile, another may be there.
const menuPlace = ref(0);
const menuTable = shallowRef<Table | null>(null);
// Where a row was last added other than here. It is told once the dialog is gone, which goes on to the
// next row in the same place, and says itself how many were added.
const addedElsewhere = ref({ isToTell: false, title: '', csv: '' });
const isTold = computed({
    get: () => addedElsewhere.value.isToTell && !dialogIsOpen.value,
    set: (isShown) => {
        addedElsewhere.value.isToTell = isShown;
    },
});
// Told again after a dialog that was only looked at, it would be taken for that one's.
watch(dialogIsOpen, (isOpen) => {
    if (isOpen) {
        addedElsewhere.value.isToTell = false;
    }
});

// The view chosen, or `null` until one is: the first the table lists is then the one shown.
const chosen = ref<string | null>(null);
const viewName = computed({
    get: () => {
        const views = held.value.table?.views ?? [];
        return chosen.value === ALL_ROWS || views.some((one) => one.name === chosen.value) ? chosen.value! : views[0]?.name ?? ALL_ROWS;
    },
    set: (name) => {
        chosen.value = name;
    },
});
const view = computed(() => held.value.table?.views.find((one) => one.name === viewName.value) ?? null);
// The day a view's `last 10d` ends with, looked at again whenever the table is, a row added included:
// one of the day after would not be listed.
const today = ref('');
watch([held, () => zones.zone], () => {
    today.value = presentIn(zones.zone).today;
}, { immediate: true });
const folded = ref<ReadonlySet<string>>(new Set());

const hasRowActions = computed(() => (held.value.table?.row_actions.length ?? 0) > 0);
const heldAt = computed(() => `${hasRowActions.value ? ACTIONS_WIDTH + 8 : 8}px`);
// The columns drawn, each with its place in a row.
const visible = computed(() => {
    const columns = (held.value.table?.columns ?? []).map((column, at) => ({ column, at }));
    const names = view.value?.columns ?? [];
    return names.length === 0 ? columns : names.flatMap((name) => columns.filter(({ column }) => column.name === name));
});
// As a column pressed says, or else as the view does.
const shownOrdering = computed<Ordering | null>(() => {
    const { sort } = view.value ?? {};
    const column = held.value.table?.columns.findIndex((one) => one.name === sort?.by) ?? -1;
    return ordering.value ?? (sort === undefined || column < 0 ? null : { column, descending: sort.descending });
});
const among = computed(() => {
    const filters = [...view.value?.where ?? [], ...narrowed.value.map(({ column, value }) => ({ column, any: [value] }))];
    return held.value.table === null || filters.length === 0 ? undefined : matching(held.value.table, filters, today.value);
});
const places = computed(() => (held.value.table === null ? [] : placesOf(held.value.table, query.value ?? '', shownOrdering.value, among.value)));

interface SummedGroup extends TableGroup {
    sums: Record<string, string>;
}
const groups = computed<SummedGroup[]>(() => {
    const { group, sum = [] } = view.value ?? {};
    const { table } = held.value;
    return table === null || group === undefined
        ? []
        : groupsOf(table, places.value, group).map((one) => ({ ...one, sums: sumsOf(table, one.places, sum) }));
});
const isAllFolded = computed(() => groups.value.every(({ value }) => folded.value.has(value)));
const totals = computed(() => (held.value.table === null ? {} : sumsOf(held.value.table, places.value, view.value?.sum ?? [])));
const hasTotals = computed(() => Object.keys(totals.value).length > 0);
const headerRows = computed(() => (hasTotals.value ? 2 : 1));

// What is listed, from the top: rows, each of a group under its heading.
type Item = { place: number; group?: undefined } | { place?: undefined; group: SummedGroup };
const items = computed<Item[]>(() => (view.value?.group === undefined
    ? places.value.map((place) => ({ place }))
    : groups.value.flatMap((group): Item[] => [{ group }, ...(folded.value.has(group.value) ? [] : group.places.map((place) => ({ place })))])));

const widths = computed(() => {
    if (held.value.table === null) {
        return [];
    }
    const all = widthsOf(held.value.table, totals.value);
    const shown = visible.value.map(({ at }) => all[at]);
    // The heading of a group is over the columns before the first added up, which may be narrow.
    if (groups.value.length > 0 && shown.length > 0) {
        const { span } = summaryCells('', totals.value)[0];
        shown[0] += Math.max(0, 180 - shown.slice(0, span).reduce((sum, width) => sum + width, 0));
    }
    return shown;
});
const tableWidth = computed(() => widths.value.reduce((sum, width) => sum + width, hasRowActions.value ? ACTIONS_WIDTH : 0));
const first = computed(() => Math.max(0, Math.min(items.value.length, Math.floor(scrollTop.value / ROW_HEIGHT)) - MARGIN));
const last = computed(() => Math.min(items.value.length, Math.ceil((scrollTop.value + height.value) / ROW_HEIGHT) + MARGIN));

const problems = computed(() => held.value.table?.problems ?? []);
const problemsText = computed(() => {
    const count = held.value.table?.problem_count ?? 0;
    return count === 1 ? '1 value or setting is not read as the table says' : `${count.toLocaleString()} values or settings are not read as the table says`;
});
const faults = computed(() => new Map(problems.value
    .filter((problem) => problem.row !== undefined && problem.column !== undefined)
    .map((problem) => [`${problem.row} ${problem.column}`, problem.message])));

const countText = computed(() => {
    const total = held.value.table!.rows.length + held.value.adding.length;
    const shown = places.value.length + held.value.adding.length;
    const rows = `${total.toLocaleString()} ${total === 1 ? 'row' : 'rows'}`;
    return shown === total ? rows : `${shown.toLocaleString()} of ${rows}`;
});

const observer = new ResizeObserver(([entry]) => {
    height.value = entry.contentRect.height;
});
watch(scroller, (element, _before, onCleanup) => {
    // Another element than the one scrolled until now, as each table read for the first time is drawn in.
    scrollTop.value = element?.scrollTop ?? 0;
    if (element !== null) {
        observer.observe(element);
        onCleanup(() => observer.unobserve(element));
    }
});

// The row a link asked for, or the table where its view does not list the row, until its dialog is closed.
let linked: HTMLElement | null = null;
watch([csv, () => JSON.stringify(props.sought)] as const, async ([path], [before], onCleanup) => {
    const { sought } = props;
    let isAskedFor = sought !== undefined;
    onCleanup(() => {
        isAskedFor = false;
    });
    if (path === before && sought === undefined) {
        return;
    }
    if (path !== before) {
        query.value = '';
        narrowed.value = [];
        ordering.value = null;
        chosen.value = null;
        folded.value = new Set();
        dialogIsOpen.value = false;
        menuIsOpen.value = false;
        scroller.value?.scrollTo({ top: 0 });
    }
    // What the browser kept of the table may be from before the row was added or changed, and its dialog
    // would hold another row, or the row as it was.
    await tables.load(path);
    if (sought === undefined || !isAskedFor) {
        return;
    }
    const { table, error } = held.value;
    const place = table === null ? null : placeSought(table, sought);
    if (place !== null) {
        await openLinked(place);
    }
    else if (error === null) {
        appStore.tellLate(`The table no longer holds the row ${'key' in sought ? sought.key : sought.name}`);
    }
    else {
        // Unread, as offline, the table may hold it all the same.
        return;
    }
    emit('answered');
}, { immediate: true });

async function openLinked(place: number): Promise<void> {
    // The rows are drawn only once they are read.
    await nextTick();
    if (dialogIsOpen.value) {
        return;
    }
    linked = scroller.value;
    const at = items.value.findIndex((item) => item.place === place);
    if (at >= 0) {
        scroller.value?.scrollTo({ top: at * ROW_HEIGHT - height.value / 2 });
        onScroll();
        await nextTick();
        linked = scroller.value?.querySelector(`[aria-rowindex="${held.value.adding.length + at + headerRows.value + 1}"]`) ?? null;
    }
    // Which the dialog gives the focus back to.
    linked?.focus({ preventScroll: true });
    edit(place);
}
watch(dialogIsOpen, (isOpen) => {
    if (!isOpen) {
        // By now the text above the table is drawn too.
        linked?.scrollIntoView({ block: 'nearest' });
        linked = null;
    }
});

// A focused row scrolled far from is drawn no longer, and would take the focus with it: the keys that
// scroll went to the page then, and in Firefox did nothing.
watch([first, last], () => {
    if (scroller.value?.contains(document.activeElement)) {
        void nextTick(() => {
            if (document.activeElement === document.body) {
                scroller.value?.focus({ preventScroll: true });
            }
        });
    }
});

// What was narrowed or put in another order is looked at from its start.
watch([query, narrowed, ordering, viewName], () => {
    scroller.value?.scrollTo({ top: 0 });
});
watch(viewName, () => {
    ordering.value = null;
    folded.value = new Set();
});

// The tables its rows are added to, whose columns the dialog asks for.
watch(() => [...new Set((held.value.table?.row_actions ?? []).flatMap((action) => action.into ?? []))].join('\n'), (others) => {
    for (const other of others.split('\n').filter((path) => path !== '' && path !== csv.value)) {
        void tables.load(other);
    }
}, { immediate: true });

// Changed on another device meanwhile, as a phone is recorded on and a PC looked at. moried answers
// an unchanged table in a few bytes.
function reload(): void {
    void tables.load(csv.value);
    // The images it names may be others now, as the listing says by their versions.
    files.refresh().catch(() => {
        // The table says why it could not be read, and the images stay as they are.
    });
}
onMounted(() => window.addEventListener('focus', reload));
onUnmounted(() => {
    observer.disconnect();
    window.removeEventListener('focus', reload);
});

function onScroll(): void {
    scrollTop.value = scroller.value?.scrollTop ?? 0;
}

function orderBy(column: number): void {
    const { column: current, descending } = ordering.value ?? {};
    ordering.value = current !== column ? { column, descending: false } : descending ? null : { column, descending: true };
}

// The cells of a heading over the rows: `label` over the columns before the first added up, and the
// sums each under its own. Where the first column is added up itself, its sum follows the label.
function summaryCells(label: string, sums: Record<string, string>): { at: number; span: number; text: string; isSum: boolean }[] {
    const textAt = (at: number) => {
        const { column } = visible.value[at];
        // Of numbers recorded, as many digits as they come to; of those worked out, as the column shows.
        return sums[column.name] === undefined ? '' : shownText(column, sums[column.name]);
    };
    const all = visible.value.map((_column, at) => at);
    const next = all.find((at) => at > 0 && textAt(at) !== '') ?? all.length;
    const own = all.length === 0 ? '' : textAt(0);
    return [
        { at: 0, span: Math.max(1, next), text: own === '' ? label : `${label}: ${own}`, isSum: false },
        ...all.slice(next).map((at) => ({ at, span: 1, text: textAt(at), isSum: true })),
    ];
}

function groupText({ value, places: { length } }: TableGroup): string {
    const column = held.value.table!.columns.find((one) => one.name === view.value!.group)!;
    const text = column.type === 'checkbox' ? (value === 'true' ? 'Yes' : value === 'false' || value === '' ? 'No' : value) : shownText(column, value);
    return `${text === '' ? `No ${column.name}` : text} (${length.toLocaleString()})`;
}

function fold(value: string): void {
    const next = new Set(folded.value);
    if (!next.delete(value)) {
        next.add(value);
    }
    folded.value = next;
}

function cellText(column: TableColumn, value: string): string {
    if (value !== '' && column.type === 'checkbox') {
        return value === 'true' ? '✓' : value === 'false' ? '' : value;
    }
    if (column.type === 'datetime') {
        return datetimeText(value, zones.zone);
    }
    return shownText(column, value);
}

function narrowTo(column: string, value: string): void {
    if (!narrowed.value.some((one) => one.column === column && one.value === value)) {
        narrowed.value = [...narrowed.value, { column, value }];
    }
}

function widenFrom(column: string, value: string): void {
    narrowed.value = narrowed.value.filter((one) => one.column !== column || one.value !== value);
    // The button pressed is gone, and the focus would be on nothing.
    scroller.value?.focus({ preventScroll: true });
}

function noteAt(path: string): RouteLocationRaw | null {
    const file = namedFile(path, holder.value);
    return file === null ? null : routeForMime(file, 'text/markdown');
}

function onRowClick(event: MouseEvent, place: number): void {
    // A link is followed, and text marked to be copied is not a press.
    if ((event.target as Element).closest('a') !== null || (window.getSelection()?.toString() ?? '') !== '') {
        return;
    }
    edit(place);
}

function edit(place: number | null): void {
    begun.value = null;
    into.value = csv.value;
    editing.value = place;
    dialogIsOpen.value = true;
}

function onRowActions(event: MouseEvent, place: number): void {
    const table = held.value.table!;
    menuTarget.value = event.currentTarget as HTMLElement;
    if (table.row_actions.length === 1) {
        takeOfRow(table.row_actions[0], place, table);
        return;
    }
    menuPlace.value = place;
    menuTable.value = table;
    menuIsOpen.value = true;
}

function takeOfRow(action: TableAction, place: number, table: Table): void {
    menuIsOpen.value = false;
    // Where the dialog gives the focus back to; the menu's item is gone by then.
    menuTarget.value?.focus({ preventScroll: true });
    void take(action, place, table);
}

/// Opens the dialog on the row an action of `table` begins, of the row at `place` where it is taken of one.
async function take(action: TableAction, place: number | null, table = held.value.table!): Promise<void> {
    // Of the row as it is now: the table may be read again while the other one is.
    const row = begunBy(table, action, place);
    const other = action.into ?? table.csv;
    if (tables.of(other).table === null && await tables.ready(other) === null) {
        appStore.tellLate(`${action.name}: ${other} could not be read${tables.of(other).error === null ? '' : `: ${tables.of(other).error}`}`);
        return;
    }
    // Another may have been opened while that was read, and hold what was typed.
    if (table.csv === csv.value && !dialogIsOpen.value) {
        begin(row, other);
    }
}

/// Has the dialog hold a row begun by an action, to be added to the table at `other`: opened for it, or
/// gone on to from the row it held.
function begin(row: BegunRow, other: string): void {
    begun.value = row;
    into.value = other;
    editing.value = null;
    dialogIsOpen.value = true;
}

function onAdded(_row: unknown, other: string): void {
    if (other === csv.value) {
        return;
    }
    addedElsewhere.value = { isToTell: true, title: tables.of(other).table?.title ?? other, csv: other };
    // Its rows may name this table's, and count in what is worked out here.
    reload();
}

function openTable(path: string): void {
    addedElsewhere.value.isToTell = false;
    openNote(tables.of(path).table?.note ?? path);
}

function openNote(path: string): void {
    void router.push(routeForMime(path, 'text/markdown'));
}

defineExpose({ reload });
</script>

<style scoped lang="scss">
.table-view {
    padding: 12px 16px;
}

.bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    margin-bottom: 8px;

    .search {
        flex: 0 1 20em;
        min-width: 10em;
    }

    // Of a long choice too, the button that lets go of it is in sight.
    .narrowed {
        max-width: 100%;

        :deep(.v-chip__content) {
            min-width: 0;
        }
    }
}

// Scrolled by itself, with its header held, below whatever the note says above it. Tall enough to be
// all that is in sight once it is scrolled to.
.scroller {
    max-height: calc(100dvh - var(--v-layout-top, 0px) - 80px);
    overflow: auto;
    border: thin solid rgba(var(--v-border-color), var(--v-border-opacity));
    border-radius: 4px;
    // Each row drawn as the last goes would otherwise move what is in sight.
    overflow-anchor: none;
}

table {
    min-width: 100%;
    table-layout: fixed;
    border-spacing: 0;
    font-size: 0.875rem;
}

thead {
    position: sticky;
    top: 0;
    z-index: 2;
    background: rgb(var(--v-theme-surface));
}

th {
    padding: 0;
    border-bottom: thin solid rgba(var(--v-border-color), var(--v-border-opacity));
    text-align: start;

    button {
        border: none;
        background: none;
        cursor: pointer;
        width: 100%;
        height: 34px;
        padding: 0 8px;
        overflow: hidden;
        text-align: inherit;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-weight: 600;
    }
}

td {
    box-sizing: border-box;
    height: 34px;
    max-height: 34px;
    padding: 0 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    border-bottom: thin solid rgba(var(--v-border-color), calc(var(--v-border-opacity) / 2));
}

.views {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 8px;
    margin-bottom: 4px;
}

// What a sum is of stays in sight as the columns are scrolled: held within its cell, which must then
// be no scroller of its own.
.total td,
.group td {
    overflow: clip;
}

.held {
    position: sticky;
    left: v-bind(heldAt);
}

thead td.actions {
    border-bottom: thin solid rgba(var(--v-border-color), var(--v-border-opacity));
}

.total td {
    border-bottom: thin solid rgba(var(--v-border-color), var(--v-border-opacity));
    font-weight: 600;
}

.group td {
    // Over whatever is behind, as the cell held at the side must be.
    background: linear-gradient(rgba(var(--v-theme-on-surface), 0.05) 0 0) rgb(var(--v-theme-surface));
    font-weight: 600;
}

.fold {
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    white-space: nowrap;
}

// Held at the side: on a phone, the row it is of is mostly scrolled away under it.
td.actions {
    position: sticky;
    left: 0;
    z-index: 1;
    padding: 0;
    text-align: center;
    background-color: rgb(var(--v-theme-surface));
}

.number {
    text-align: end;
    font-variant-numeric: tabular-nums;
}

.row {
    cursor: pointer;

    &:hover,
    &:focus-visible {
        background: rgba(var(--v-theme-on-surface), 0.05);
    }
}

.adding {
    opacity: 0.6;
}

.faulty {
    background: rgba(var(--v-theme-warning), 0.18);
}

.choice {
    display: inline-block;
    margin-inline-end: 4px;
    padding: 0 6px;
    border: none;
    border-radius: 8px;
    background: rgba(var(--v-theme-on-surface), 0.08);
    color: inherit;
    font: inherit;
    line-height: 1.5;
    cursor: pointer;

    &:hover {
        background: rgba(var(--v-theme-on-surface), 0.16);
    }
}

// Within the row, whose height says where the rows not drawn would be.
.image {
    display: inline-block;
    max-width: 100%;
    max-height: 26px;
    vertical-align: middle;

    // Its name is no text of the row, to be seen for a moment before its turn to be fetched.
    &:not([src]) {
        visibility: hidden;
    }
}

.to-row {
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
}
</style>
