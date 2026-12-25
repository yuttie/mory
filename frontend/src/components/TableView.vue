<!-- The rows of a table: the last recorded first, narrowed by what is typed and put in the order of a
     column pressed. Only the rows in sight are drawn, so a table of thousands is as quick as one of
     ten. -->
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
            <span
                v-if="held.table !== null"
                class="text-caption text-medium-emphasis"
                role="status"
            >{{ countText }}</span>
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
                    v-bind:to="{ name: 'Note', params: { path: csv.split('/') }, query: { view: 'text' } }"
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
                v-bind:aria-rowcount="places.length + held.adding.length + 1"
            >
                <colgroup>
                    <col
                        v-for="(width, index) of widths"
                        v-bind:key="index"
                        v-bind:style="{ width: `${width}px` }"
                    >
                </colgroup>
                <thead>
                    <tr>
                        <th
                            v-for="(column, index) of held.table.columns"
                            v-bind:key="column.name"
                            v-bind:aria-sort="ordering?.column !== index ? undefined : ordering.descending ? 'descending' : 'ascending'"
                            v-bind:class="{ number: isNumber(column) }"
                        >
                            <button
                                type="button"
                                v-bind:title="column.name"
                                v-on:click="orderBy(index)"
                            >
                                {{ column.name }}<v-icon
                                    v-if="ordering?.column === index"
                                    size="small"
                                >
                                    {{ ordering.descending ? mdiArrowDown : mdiArrowUp }}
                                </v-icon>
                            </button>
                        </th>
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
                            v-for="column of held.table.columns"
                            v-bind:key="column.name"
                            v-bind:class="{ number: isNumber(column) }"
                        >
                            {{ cellText(column, row[column.name] ?? '') }}
                        </td>
                    </tr>
                    <tr
                        v-if="first > 0"
                        aria-hidden="true"
                        v-bind:style="{ height: `${first * ROW_HEIGHT}px` }"
                    />
                    <tr
                        v-for="(place, index) of places.slice(first, last)"
                        v-bind:key="place"
                        v-bind:aria-rowindex="held.adding.length + first + index + 2"
                        class="row"
                        tabindex="0"
                        v-on:click="onRowClick($event, place)"
                        v-on:keydown.enter.self="edit(place)"
                    >
                        <td
                            v-for="(column, at) of held.table.columns"
                            v-bind:key="column.name"
                            v-bind:class="{ number: isNumber(column), faulty: faults.has(`${place} ${column.name}`) }"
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
                            <template v-else-if="column.type === 'choice' || column.type === 'choices'">
                                <span
                                    v-for="choice of column.type === 'choice' ? [held.table.rows[place][at]] : choicesOf(held.table.rows[place][at])"
                                    v-bind:key="choice"
                                    class="choice"
                                >{{ choice }}</span>
                            </template>
                            <template v-else>
                                {{ cellText(column, held.table.rows[place][at]) }}
                            </template>
                        </td>
                    </tr>
                    <tr
                        v-if="last < places.length"
                        aria-hidden="true"
                        v-bind:style="{ height: `${(places.length - last) * ROW_HEIGHT}px` }"
                    />
                </tbody>
            </table>
            <p
                v-if="places.length === 0 && held.adding.length === 0"
                class="text-medium-emphasis pa-4"
            >
                {{ held.table.rows.length === 0 ? 'No rows yet.' : 'No row holds that.' }}
            </p>
        </div>
        <TableRowDialog
            v-model="dialogIsOpen"
            v-bind:csv="csv"
            v-bind:row="editing"
            v-on:note="openNote"
        />
    </section>
</template>

<script lang="ts" setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRouter, type RouteLocationRaw } from 'vue-router';

import { mdiArrowDown, mdiArrowUp, mdiCheck, mdiMagnify, mdiPlus } from '@mdi/js';

import TableRowDialog from '@/components/TableRowDialog.vue';
import { routeForMime } from '@/file-route';
import { linkedFile } from '@/note-links';
import { useTablesStore } from '@/stores/tables';
import { useZoneStore } from '@/stores/zone';
import { type Ordering, type TableColumn, choicesOf, csvPathOf, datetimeText, placesOf, widthsOf } from '@/tables';

const props = defineProps<{
    /// The table's note or its CSV file.
    path: string;
}>();

const router = useRouter();
const tables = useTablesStore();
const zones = useZoneStore();

// Each row is as tall as this, which is what says where the ones not drawn would be.
const ROW_HEIGHT = 34;
// Drawn above and below those in sight, for a scroll to find them there.
const MARGIN = 12;

const csv = computed(() => csvPathOf(props.path));
const held = computed(() => tables.of(csv.value));
const query = ref<string | null>('');
const ordering = ref<Ordering | null>(null);
const scroller = ref<HTMLElement | null>(null);
const scrollTop = ref(0);
const height = ref(600);
const dialogIsOpen = ref(false);
const editing = ref<number | null>(null);

const places = computed(() => (held.value.table === null ? [] : placesOf(held.value.table, query.value ?? '', ordering.value)));
const widths = computed(() => (held.value.table === null ? [] : widthsOf(held.value.table)));
const tableWidth = computed(() => widths.value.reduce((sum, width) => sum + width, 0));
const first = computed(() => Math.max(0, Math.min(places.value.length, Math.floor(scrollTop.value / ROW_HEIGHT)) - MARGIN));
const last = computed(() => Math.min(places.value.length, Math.ceil((scrollTop.value + height.value) / ROW_HEIGHT) + MARGIN));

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

watch(csv, (path) => {
    query.value = '';
    ordering.value = null;
    dialogIsOpen.value = false;
    scroller.value?.scrollTo({ top: 0 });
    void tables.load(path);
}, { immediate: true });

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
watch([query, ordering], () => {
    scroller.value?.scrollTo({ top: 0 });
});

// Changed on another device meanwhile, as a phone is recorded on and a PC looked at. moried answers
// an unchanged table in a few bytes.
function reload(): void {
    void tables.load(csv.value);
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

function isNumber(column: TableColumn): boolean {
    return column.type === 'integer' || column.type === 'number';
}

function cellText(column: TableColumn, value: string): string {
    if (value !== '' && column.type === 'checkbox') {
        return value === 'true' ? '✓' : value === 'false' ? '' : value;
    }
    if (column.type === 'datetime') {
        return datetimeText(value, zones.zone);
    }
    return value !== '' && column.unit !== undefined ? `${value} ${column.unit}` : value;
}

function noteAt(link: string): RouteLocationRaw | null {
    const file = linkedFile(encodeURI(link).replace(/[?#]/g, encodeURIComponent), held.value.table?.note ?? csv.value);
    return file === null ? null : routeForMime(file.path, 'text/markdown');
}

function onRowClick(event: MouseEvent, place: number): void {
    // A link is followed, and text marked to be copied is not a press.
    if ((event.target as Element).closest('a') !== null || (window.getSelection()?.toString() ?? '') !== '') {
        return;
    }
    edit(place);
}

function edit(place: number | null): void {
    editing.value = place;
    dialogIsOpen.value = true;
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

th {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 0;
    background: rgb(var(--v-theme-surface));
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
    border-radius: 8px;
    background: rgba(var(--v-theme-on-surface), 0.08);
    line-height: 1.5;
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
