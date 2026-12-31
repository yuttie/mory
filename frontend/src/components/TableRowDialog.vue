<!-- One row of a table, to fill in or to change, with a field for each column by its type. A new row
     is shown in the table at once and written behind, so the dialog closes, or is ready for the next
     one, without waiting; what moried refuses is told with what was typed. A row that is there is
     changed only as moried has made the change. -->
<template>
    <v-dialog
        v-model="open"
        v-bind:persistent="busy || isTouched"
        max-width="560"
        scrollable
        v-on:after-enter="focusFirst"
        v-on:after-leave="returnFocus"
    >
        <v-card
            v-bind:title="begun?.title ?? `${row === null ? 'Add to' : 'Change a row of'} ${name}`"
            v-bind:subtitle="begun === undefined ? undefined : `Add to ${name}`"
        >
            <v-card-text>
                <!-- Drawn anew for each row an action goes on to, for the focus to begin in it. What is
                     typed while moried is waited for would be in no row, so none is taken then; a
                     disabled form would lose the focus as well. -->
                <v-form
                    v-bind:id="formId"
                    v-bind:key="round"
                    ref="form"
                    v-bind:readonly="busy"
                    v-on:submit.prevent="save"
                    v-on:focusin="onFocus"
                >
                    <div
                        v-for="(column, index) of shown"
                        v-bind:key="column.name"
                        class="field"
                    >
                        <!-- A few choices are one press each, where a menu would be two. -->
                        <v-input
                            v-if="chipsOf(column) !== null"
                            v-slot="{ messagesId }"
                            v-bind:model-value="values[column.name]"
                            v-bind:rules="rulesOf(column)"
                            v-bind:disabled="column.unread"
                            hide-details="auto"
                        >
                            <div>
                                <div
                                    v-bind:id="`${formId}-${index}`"
                                    class="text-caption text-medium-emphasis"
                                >
                                    {{ labelOf(column) }}
                                </div>
                                <!-- A yes or no asked so is read out with its name, its answer and what is
                                     wrong with it, as the checkbox it stands for is. -->
                                <v-chip-group
                                    v-bind:model-value="column.type === 'choices' ? choicesOf(values[column.name]) : values[column.name]"
                                    v-bind:multiple="column.type === 'choices'"
                                    v-bind:role="column.type === 'checkbox' ? 'group' : undefined"
                                    v-bind:aria-labelledby="`${formId}-${index}`"
                                    v-bind:aria-describedby="column.type === 'checkbox' ? messagesId.value : undefined"
                                    column
                                    selected-class="text-primary"
                                    v-on:update:model-value="setChoice(column, $event)"
                                >
                                    <v-chip
                                        v-for="{ value, title } of chipsOf(column)"
                                        v-bind:key="value"
                                        v-bind:value="value"
                                        v-bind:role="column.type === 'checkbox' ? 'button' : undefined"
                                        v-bind:aria-pressed="column.type === 'checkbox' ? values[column.name] === value : undefined"
                                        filter
                                        variant="outlined"
                                    >
                                        {{ title }}
                                    </v-chip>
                                </v-chip-group>
                            </div>
                        </v-input>
                        <v-checkbox
                            v-else-if="column.type === 'checkbox'"
                            v-bind:model-value="values[column.name] === 'true'"
                            v-bind:label="labelOf(column)"
                            v-bind:disabled="column.unread"
                            hide-details="auto"
                            v-on:update:model-value="set(column, $event ? 'true' : 'false')"
                        />
                        <v-autocomplete
                            v-else-if="column.type === 'relation' || column.type === 'choice'"
                            v-model:search="searches[column.name]"
                            v-bind:model-value="values[column.name] || null"
                            v-bind:items="itemsOf(column)"
                            v-bind:label="labelOf(column)"
                            v-bind:rules="rulesOf(column)"
                            v-bind:disabled="column.unread"
                            v-bind:autofocus="index === firstTyped"
                            v-bind:clearable="!busy"
                            auto-select-first
                            hide-details="auto"
                            v-on:update:model-value="set(column, $event ?? '')"
                            v-on:focus="delete unpicked[column.name]"
                            v-on:blur="onLeft(column)"
                        >
                            <template
                                v-if="column.type === 'relation'"
                                #append-item
                            >
                                <v-list-item
                                    v-if="canAddTo(column)"
                                    v-bind:prepend-icon="mdiPlus"
                                    v-bind:title="`Add “${typedIn(column)}” to ${nameOf(column.to!)}…`"
                                    v-on:click="addTo(column)"
                                />
                            </template>
                            <template
                                v-if="canAddTo(column)"
                                #no-data
                            />
                        </v-autocomplete>
                        <v-combobox
                            v-else-if="column.type === 'choices'"
                            v-bind:model-value="choicesOf(values[column.name])"
                            v-bind:items="itemsOf(column)"
                            v-bind:label="labelOf(column)"
                            v-bind:rules="rulesOf(column)"
                            v-bind:disabled="column.unread"
                            v-bind:autofocus="index === firstTyped"
                            v-bind:delimiters="[SEPARATOR]"
                            multiple
                            chips
                            closable-chips
                            hide-details="auto"
                            v-on:update:model-value="setChoice(column, $event)"
                        />
                        <v-textarea
                            v-else-if="column.multiline"
                            v-bind:model-value="values[column.name]"
                            v-bind:label="labelOf(column)"
                            v-bind:rules="rulesOf(column)"
                            v-bind:disabled="column.unread"
                            v-bind:autofocus="index === firstTyped"
                            rows="2"
                            auto-grow
                            hide-details="auto"
                            v-on:update:model-value="set(column, $event)"
                        />
                        <v-text-field
                            v-else
                            v-bind:id="`${formId}-${index}`"
                            v-bind:model-value="shownIn(column)"
                            v-bind:label="labelOf(column)"
                            v-bind:type="INPUT_TYPES[column.type] ?? 'text'"
                            v-bind:step="column.type === 'datetime' ? 1 : column.step ?? (column.type === 'number' ? 'any' : undefined)"
                            v-bind:inputmode="column.type === 'number' ? 'decimal' : column.type === 'integer' ? 'numeric' : undefined"
                            v-bind:suffix="column.unit"
                            v-bind:rules="rulesOf(column)"
                            v-bind:disabled="column.unread"
                            v-bind:autofocus="index === firstTyped"
                            v-bind:hint="hintOf(column)"
                            v-bind:persistent-hint="hintOf(column) !== undefined"
                            v-bind:hide-details="hintOf(column) === undefined ? 'auto' : false"
                            v-on:update:model-value="setTyped(column, $event ?? '')"
                        >
                            <template
                                v-if="column.type === 'note' && row !== null && values[column.name] === ''"
                                #append
                            >
                                <v-btn
                                    variant="tonal"
                                    size="small"
                                    v-bind:disabled="busy || isTouched"
                                    v-bind:title="isTouched ? 'Save what you changed first' : undefined"
                                    v-on:click="makeNote(column)"
                                >
                                    New note
                                </v-btn>
                            </template>
                        </v-text-field>
                        <TableImage
                            v-if="column.type === 'image' && isImageName(values[column.name].trim())"
                            class="image"
                            v-bind:path="values[column.name].trim()"
                            v-bind:note="made?.note ?? csv"
                        />
                    </div>
                    <v-btn
                        v-if="shown.length < columns.length"
                        variant="text"
                        size="small"
                        v-on:click="isWhole = true"
                    >
                        Show all fields
                    </v-btn>
                </v-form>
                <v-alert
                    v-if="failure !== null"
                    type="error"
                    variant="tonal"
                    class="mt-4"
                >
                    {{ failure }}
                </v-alert>
                <v-alert
                    v-if="confirming"
                    type="warning"
                    variant="tonal"
                    class="mt-4"
                >
                    Delete this row?
                </v-alert>
            </v-card-text>
            <!-- Below what scrolls, so that they are there however many fields the row has. -->
            <div
                v-if="rowActions.length > 0 && !confirming"
                class="row-actions"
                role="group"
                v-bind:aria-labelledby="`${formId}-then`"
            >
                <span
                    v-bind:id="`${formId}-then`"
                    class="then text-caption text-medium-emphasis"
                >{{ row === null ? 'Add, then' : isTouched ? 'Save, then' : 'From this row' }}</span>
                <v-btn
                    v-for="action of rowActions"
                    v-bind:key="action.name"
                    variant="tonal"
                    size="small"
                    v-bind:disabled="busy"
                    v-on:click="goOnWith(action)"
                >
                    {{ action.name }}
                </v-btn>
            </div>
            <v-card-actions v-if="confirming">
                <v-spacer />
                <v-btn
                    v-bind:disabled="busy"
                    v-on:click="confirming = false"
                >
                    Keep it
                </v-btn>
                <v-btn
                    color="error"
                    v-bind:loading="busy"
                    v-on:click="remove"
                >
                    Delete
                </v-btn>
            </v-card-actions>
            <v-card-actions v-else>
                <v-btn
                    v-if="row !== null"
                    color="error"
                    v-bind:disabled="busy"
                    v-on:click="confirming = true"
                >
                    Delete
                </v-btn>
                <span
                    v-else-if="added > 0"
                    class="text-caption text-medium-emphasis ms-2"
                    role="status"
                >{{ added }} added</span>
                <v-spacer />
                <v-btn
                    v-bind:disabled="busy"
                    v-on:click="open = false"
                >
                    {{ added > 0 && !isTouched ? 'Close' : 'Cancel' }}
                </v-btn>
                <v-btn
                    type="submit"
                    v-bind:form="formId"
                    color="primary"
                    v-bind:loading="busy"
                >
                    {{ row === null ? 'Add' : 'Save' }}
                </v-btn>
            </v-card-actions>
        </v-card>
        <!-- A row of the table a relation names, made on the way to naming it. -->
        <TableRowDialog
            v-if="making !== null"
            v-model="making.open"
            v-bind:csv="making.csv"
            v-bind:row="null"
            v-bind:initial="making.initial"
            once
            v-on:added="named"
        />
    </v-dialog>
</template>

<script lang="ts" setup>
import { computed, nextTick, reactive, ref, useId, watch } from 'vue';

import { mdiPlus } from '@mdi/js';

import TableImage from '@/components/TableImage.vue';
import { statusOf } from '@/api';
import { useAppStore } from '@/stores/app';
import { useTablesStore } from '@/stores/tables';
import { useZoneStore } from '@/stores/zone';
import { isPlanDate } from '@/plans';
import { presentIn } from '@/present';
import {
    type BegunRow, type ColumnType, type RowValues, type Table, type TableAction, type TableChange, type TableColumn,
    begunBy, begunFrom, choicesOf, faultOf, isImageName, needsWrittenRow, placeOf, rowAt, SEPARATOR,
} from '@/tables';
import { taskInstant, withOffset } from '@/urgency';

const props = defineProps<{
    csv: string;
    /// The row to change, by its place in the table shown, or `null` for a new one.
    row: number | null;
    /// What a new row starts with besides its defaults.
    initial?: RowValues;
    /// What an action began it with, and which fields are to be gone over.
    begun?: BegunRow;
    /// Whether to add a single row and wait for it, as one that is then to be named needs.
    once?: boolean;
}>();

const emit = defineEmits<{
    /// Once moried has it, with the table it was added to.
    (e: 'added', values: RowValues, csv: string): void;
    (e: 'note', path: string): void;
    /// To go on to a row begun from the one held here, to be added to the table at `csv`.
    (e: 'next', row: BegunRow, csv: string): void;
}>();

const open = defineModel<boolean>({ required: true });

const tables = useTablesStore();
const zones = useZoneStore();
const appStore = useAppStore();

// More than these would fill the dialog, and are found by typing.
const MAX_CHIPS = 8;
const INPUT_TYPES: Partial<Record<ColumnType, string>> = { integer: 'number', number: 'number', date: 'date', datetime: 'datetime-local', url: 'url' };

const formId = useId();
const form = ref<{ validate: () => Promise<{ valid: boolean }>; resetValidation: () => void; $el: HTMLElement } | null>(null);
const values = reactive<RowValues>({});
const searches = reactive<Record<string, string>>({});
// What was typed in a field to pick by, and left there unpicked.
const unpicked = reactive<Record<string, string>>({});
// What was typed for each datetime, with what it was kept as. Chromium gives a year at each digit, as
// 0002 for the first of 2026, and one shown again by way of its offset is not that year any more.
const typedTimes: Record<string, { text: string; value: string }> = {};
// The table and the row as they were when the dialog opened: the change is made of them, whatever is
// read of the table meanwhile.
const made = ref<Table | null>(null);
const before = ref<RowValues>({});
let opener: HTMLElement | null = null;
const busy = ref(false);
const failure = ref<string | null>(null);
const confirming = ref(false);
const added = ref(0);
const making = ref<{ open: boolean; csv: string; column: string; initial: RowValues } | null>(null);

// Whether the fields an action has nobody go over are shown all the same.
const isWhole = ref(false);
// How many rows the dialog has held.
const round = ref(0);
// Whether the first field is still to take the focus with what an action put in it.
let isToSelect = false;

const columns = computed(() => (made.value?.columns ?? []).filter((column) => column.formula === undefined));
const shown = computed(() => {
    const edit = props.begun?.edit ?? [];
    return isWhole.value || edit.length === 0 ? columns.value : columns.value.filter((column) => edit.includes(column.name));
});
const rowActions = computed(() => (props.once ? [] : made.value?.row_actions ?? []));
const name = computed(() => made.value?.title ?? nameOf(props.csv));
const isTouched = computed(() => columns.value.some((column) => values[column.name] !== before.value[column.name]));
// The first field a new row is typed in: past a date, which its default mostly has right, and any other
// that is filled in, unless an action filled in them all.
const firstTyped = computed(() => {
    if (props.row !== null) {
        return -1;
    }
    const isTyped = (column: TableColumn) => column.unread !== true && chipsOf(column) === null && column.type !== 'checkbox';
    const first = shown.value.findIndex((column) => isTyped(column) && before.value[column.name] === '');
    return first >= 0 || props.begun === undefined ? first : shown.value.findIndex((column) => isTyped(column) && column.type !== 'date' && column.type !== 'datetime');
});

function nameOf(csv: string): string {
    return tables.of(csv).table?.title ?? csv.slice(csv.lastIndexOf('/') + 1).replace(/\.csv$/, '');
}

watch([open, () => props.begun], ([isOpen, begun], [wasOpen, before]) => {
    if (isOpen && wasOpen !== true) {
        opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        added.value = 0;
        begin();
    }
    else if (isOpen && begun !== before) {
        begin();
        passOverLeft();
        void nextTick(focusFirst);
    }
}, { immediate: true });

function begin(): void {
    round.value += 1;
    const { table } = tables.of(props.csv);
    made.value = table;
    failure.value = null;
    confirming.value = false;
    isWhole.value = false;
    making.value = null;
    for (const name of Object.keys(unpicked)) {
        delete unpicked[name];
    }
    fill(props.row === null ? { ...defaults(), ...props.begun?.values, ...props.initial } : table === null ? {} : rowAt(table, props.row));
    // The rows a relation names, which may never have been read, or have changed since.
    for (const to of new Set(columns.value.map((column) => column.to))) {
        if (to !== undefined && to !== props.csv) {
            void tables.load(to);
        }
    }
    isToSelect = props.begun !== undefined && firstTyped.value >= 0;
}

// What is left of a double click on the action gone on with comes where something of the next row is by
// then, as another action or Add, and beside a dialog that is less high: it presses nothing. It ends with
// the next press, so nothing is to be undone as the dialog goes.
const PRESSES = ['pointerdown', 'mousedown', 'click'] as const;
let wentOnAt = 0;
let isLeft = false;

function passOverLeft(): void {
    wentOnAt = performance.now();
    isLeft = true;
    for (const type of PRESSES) {
        window.addEventListener(type, passOver, true);
    }
}

function passOver(event: MouseEvent): void {
    if (event.type === 'pointerdown') {
        // A browser may count each tap of two as the first. Nobody has seen the row this soon.
        isLeft = (event as PointerEvent).pointerType !== 'mouse' && performance.now() - wentOnAt < 300;
        return;
    }
    // One of a key is of no press.
    if (event.detail === 0) {
        return;
    }
    isLeft ||= event.detail > 1;
    if (isLeft) {
        // Of the button going down too, which would take the focus from the field.
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
    }
    for (const type of PRESSES) {
        window.removeEventListener(type, passOver, true);
    }
}

// Vuetify's autofocus goes to the first input of a field, which is a hidden one in a field to pick by
// that holds a value, as an action gives it.
function focusFirst(): void {
    const drawn = form.value?.$el;
    if (drawn?.contains(document.activeElement) === false) {
        drawn.querySelectorAll('.field')[firstTyped.value]?.querySelector<HTMLElement>('input:not([type="hidden"]), textarea')?.focus();
    }
}

// What an action put in the first field is mostly typed over, as the weight of the load before is.
function onFocus({ target }: FocusEvent): void {
    if (isToSelect && target instanceof HTMLInputElement) {
        target.select();
    }
    isToSelect = false;
}

// To the row or the button it was opened from, for the keys to go on from there: Vuetify gives the focus
// back only to a dialog's activator.
function returnFocus(): void {
    if (opener?.isConnected && (document.activeElement === null || document.activeElement === document.body)) {
        opener.focus({ preventScroll: true });
    }
}

function fill(row: RowValues): void {
    before.value = Object.fromEntries(columns.value.map((column) => [column.name, row[column.name] ?? '']));
    Object.assign(values, before.value);
}

// As moried works them out for a row added without them, so that its reader sees them first.
function defaults(): RowValues {
    const { today, now, zone } = presentIn(zones.zone);
    return Object.fromEntries(columns.value.map((column) => {
        const written = props.begun?.clock[column.name] ?? column.default;
        return [
            column.name,
            written === '=today' ? today
                : written === '=now' ? withOffset(now, zone)
                : written ?? '',
        ];
    }));
}

function labelOf(column: TableColumn): string {
    return column.required || isKey(column) ? `${column.name} *` : column.name;
}

function isKey(column: TableColumn): boolean {
    return made.value?.key === column.name;
}

interface Chip {
    value: string;
    title: string;
}
const ANSWERS: Chip[] = [{ value: 'true', title: 'Yes' }, { value: 'false', title: 'No' }];

function chipsOf(column: TableColumn): Chip[] | null {
    const { options } = column;
    // One left unticked would not tell a no from one forgotten, so a checkbox that must say, and is given
    // nothing to say by itself, is asked.
    if (column.type === 'checkbox') {
        return column.required && column.default === undefined ? ANSWERS : null;
    }
    // A value that is no option, as one written by hand, needs a field that can show it.
    const isKnown = options !== undefined && choicesOf(before.value[column.name] ?? '').every((value) => options.includes(value));
    return (column.type === 'choice' || column.type === 'choices') && isKnown && options.length <= MAX_CHIPS
        ? options.map((option) => ({ value: option, title: option }))
        : null;
}

function itemsOf(column: TableColumn): string[] {
    if (column.type === 'relation') {
        return keysOf(column.to!);
    }
    if (column.options !== undefined) {
        return column.options;
    }
    const table = made.value;
    const index = table?.columns.findIndex((one) => one.name === column.name) ?? -1;
    return [...new Set((table?.rows ?? []).flatMap((row) => choicesOf(row[index])))].sort();
}

// The last recorded first, which is what is mostly named again.
function keysOf(csv: string): string[] {
    const { table } = tables.of(csv);
    const index = table?.columns.findIndex((column) => column.name === table.key) ?? -1;
    return index < 0 ? [] : [...new Set(table!.rows.map((row) => row[index]).filter((key) => key !== ''))].reverse();
}

function rulesOf(column: TableColumn): (() => true | string)[] {
    return [
        () => !isUnreadable(column) || 'This does not read as typed',
        () => unpicked[column.name] === undefined || `“${unpicked[column.name]}” was typed here, and nothing picked`,
        // A row there already may hold what its column does not take, which only a change of it mends.
        () => (props.row !== null && values[column.name] === before.value[column.name]
            ? true
            : faultOf(column, values[column.name].trim(), isKey(column)) ?? true),
    ];
}

// Whether the browser shows what was typed and gives it as nothing, as Firefox does `1,5` in a number:
// saved, the cell would be empty, and nobody told.
function isUnreadable(column: TableColumn): boolean {
    const field = document.getElementById(`${formId}-${shown.value.indexOf(column)}`);
    return field instanceof HTMLInputElement && field.validity.badInput;
}

function set(column: TableColumn, value: string): void {
    values[column.name] = value;
}

function setChoice(column: TableColumn, value: string | string[] | undefined): void {
    // The chips of a read-only form can be pressed all the same.
    if (busy.value) {
        return;
    }
    set(column, Array.isArray(value) ? value.map((part) => part.trim()).filter((part) => part !== '').join(SEPARATOR) : value ?? '');
}

// The browser shows a field of a type as empty where the row holds what the type does not take, though
// that stays there until the field is changed.
function hintOf(column: TableColumn): string | undefined {
    if (column.unread) {
        return 'What the schema says of it does not read.';
    }
    const value = values[column.name] ?? '';
    const isHeld = props.row !== null && value !== '' && value === before.value[column.name];
    const isShown = column.type === 'date' ? isPlanDate(value)
        : column.type === 'datetime' ? shownIn(column) !== ''
            : (column.type !== 'integer' && column.type !== 'number') || faultOf(column, value, false) === null;
    return isHeld && !isShown ? `The row holds “${value}”, which stays unless another is given.` : undefined;
}

// A datetime is picked on moried's clock, where a time in a note is read, and kept with its offset.
function shownIn(column: TableColumn): string {
    const value = values[column.name] ?? '';
    if (column.type !== 'datetime' || value === '') {
        return value;
    }
    const typed = typedTimes[column.name];
    if (typed?.value === value) {
        return typed.text;
    }
    const instant = taskInstant(value, zones.zone);
    return instant === undefined ? '' : presentIn(zones.zone, instant).now.replace(' ', 'T');
}

function setTyped(column: TableColumn, text: string): void {
    // A year of more digits than four is no part of a datetime, which moried says as it refuses it.
    const [, date, time, seconds = ':00'] = /^(\d{4}-\d\d-\d\d)T(\d\d:\d\d)(:\d\d)?$/.exec(text) ?? [];
    if (column.type !== 'datetime' || date === undefined) {
        set(column, text);
        return;
    }
    const value = withOffset(`${date} ${time}${seconds}`, zones.zone);
    typedTimes[column.name] = { text, value };
    set(column, value);
}

// The field empties itself as it is left, which pressing Add does, and the row would be recorded without
// what was typed, unseen.
function onLeft(column: TableColumn): void {
    const typed = typedIn(column);
    if (typed !== '' && typed !== values[column.name].trim()) {
        unpicked[column.name] = typed;
    }
}

function typedIn(column: TableColumn): string {
    return (searches[column.name] ?? '').trim();
}

function canAddTo(column: TableColumn): boolean {
    const { table } = tables.of(column.to ?? '');
    return column.type === 'relation' && typedIn(column) !== '' && table != null && table.key !== null && !keysOf(column.to!).includes(typedIn(column));
}

function addTo(column: TableColumn): void {
    const key = tables.of(column.to!).table?.key;
    if (key != null) {
        making.value = { open: true, csv: column.to!, column: column.name, initial: { [key]: typedIn(column) } };
    }
}

function named(row: RowValues): void {
    const key = making.value === null ? null : tables.of(making.value.csv).table?.key;
    if (making.value !== null && key != null) {
        values[making.value.column] = row[key];
        delete unpicked[making.value.column];
    }
}

/// The row as it is to be sent, or `null` where something in it is not taken, which is then shown.
async function checked(): Promise<RowValues | null> {
    // A combobox keeps what was typed in it only as the focus leaves it.
    (document.activeElement as HTMLElement | null)?.blur();
    await nextTick();
    // One that is wrong is no use to be told of where it cannot be seen.
    if (columns.value.some((column) => !shown.value.includes(column) && rulesOf(column).some((rule) => rule() !== true))) {
        isWhole.value = true;
        await nextTick();
    }
    if (!(await form.value!.validate()).valid) {
        // A question the focus began past may be scrolled out of sight, and nothing would seem to happen.
        // To the middle, as what is wrong with it is still opening below it.
        await nextTick();
        form.value?.$el.querySelector('.v-input--error')?.scrollIntoView({ block: 'center' });
        return null;
    }
    // The key too: a relation is read without white space around it, so could not name one that has any,
    // as a phone's keyboard leaves after a word it completes.
    return Object.fromEntries(columns.value
        .filter((column) => column.unread !== true)
        .map((column) => [column.name, column.type === 'text' && !isKey(column) ? values[column.name] : values[column.name].trim()]));
}

// What was typed over, and nothing for having been trimmed here: moried would hold a cell nobody touched
// to its type.
function changedOf(written: RowValues): RowValues {
    return Object.fromEntries(Object.entries(written).filter(([column]) => values[column] !== before.value[column]));
}

/// Writes the row held, if it is new or was changed, and goes on to the one `action` begins from it.
async function goOnWith(action: TableAction): Promise<void> {
    if (busy.value) {
        return;
    }
    const { csv, row } = props;
    // Of a row that reads as it did too: what was typed in it and is not taken would be passed over.
    const written = await checked();
    if (written === null || busy.value) {
        return;
    }
    if (row === null && isBlank(written)) {
        failure.value = BLANK;
        return;
    }
    const into = action.into ?? csv;
    busy.value = true;
    failure.value = null;
    try {
        // Before anything is written: with nowhere to go on to, the row would stay here, to be added twice.
        if (await tables.ready(into) === null) {
            failure.value = `${into} could not be read${tables.of(into).error === null ? '' : `: ${tables.of(into).error}`}.`;
            return;
        }
        if (row === null && !needsWrittenRow(action)) {
            addBehind(written);
            added.value += 1;
            emit('next', begunFrom(action, written), into);
            return;
        }
        const place = row === null || isTouched.value ? await writtenAt(written) : row;
        if (place === null || !open.value) {
            return;
        }
        // As the table read with the row has it: what a formula comes to is known by a number of its own
        // in each reading, which changes with the actions.
        const known = made.value!.row_actions.find((one) => one.name === action.name && one.into === action.into);
        if (known === undefined) {
            appStore.tellLate(`The row of ${name.value} was saved, but there is no action ${action.name} any more to go on with.`);
            open.value = false;
            return;
        }
        emit('next', begunBy(made.value!, known, place), into);
    }
    finally {
        busy.value = false;
    }
}

/// Writes the row held and waits for moried to have it, since what an action sets by a formula is worked
/// out there. Returns its place in the table as it then is, which `made` becomes, or `null` where the
/// row was not written, which is said.
async function writtenAt(written: RowValues): Promise<number | null> {
    const { csv, row } = props;
    const changed = row === null ? written : changedOf(written);
    const expected = row === null ? written : { ...before.value, ...changed };
    let left: string;
    try {
        const answer = row === null ? await tables.add(csv, written) : await tables.change(made.value!, [{ kind: 'update', row, values: changed }]);
        if (row === null && answer.commit === null) {
            failure.value = `The row was not added: ${ALIKE}`;
            return null;
        }
        left = answer.version;
    }
    catch (error) {
        failure.value = row === null && isUnanswered(error) ? `No answer came (${messageOf(error)}). ${LOOK}` : messageOf(error);
        return null;
    }
    if (row === null) {
        added.value += 1;
        emit('added', written, csv);
    }
    const { table } = tables.of(csv);
    const place = table === null ? null : placeOf(table, expected, row, left);
    if (place === null) {
        // Written, though the table shown is not read since: left here, it would be added again.
        appStore.tellLate(`The row of ${name.value} was saved, but the table could not be read again to go on from it.`);
        open.value = false;
        return null;
    }
    made.value = table;
    return place;
}

function isBlank(row: RowValues): boolean {
    return Object.values(row).every((value) => value === '');
}

const BLANK = 'Fill in something first.';
const LOOK = 'Look whether it is there before adding it again.';
// moried cannot tell a second row alike from the one before sent again, and so passes it over.
const ALIKE = 'one that reads the same was added since the table was read. Add it again if it is another.';

// Without an answer it may have been written all the same, and one sent again would be a second.
function isUnanswered(error: unknown): boolean {
    return error instanceof Error && error.cause === undefined && statusOf(error) === undefined;
}

/// Adds a row without waiting for it. What goes wrong is told over whatever is shown by then, with the
/// row to copy: the dialog may hold the next.
function addBehind(written: RowValues): void {
    const { csv } = props;
    const table = name.value;
    const tell = (why: string, what = 'was not added') => {
        const lost = Object.entries(written).filter(([, value]) => value !== '').map(([column, value]) => `${column}: ${value}`).join('\n');
        appStore.tellLate(`A row ${what} to ${table}: ${why}`, lost);
    };
    tables.add(csv, written).then((changed) => {
        if (changed.commit === null) {
            tell(ALIKE);
            return;
        }
        emit('added', written, csv);
    }, (error: unknown) => {
        if (isUnanswered(error)) {
            tell(`no answer came (${messageOf(error)}). ${LOOK}`, 'may not have been added');
            return;
        }
        tell(messageOf(error));
    });
}

async function save(): Promise<void> {
    if (busy.value || confirming.value) {
        return;
    }
    const written = await checked();
    if (written === null) {
        return;
    }
    if (props.row !== null) {
        const changed = changedOf(written);
        if (Object.keys(changed).length === 0) {
            open.value = false;
            return;
        }
        await run([{ kind: 'update', row: props.row, values: changed }]);
        return;
    }
    if (props.once) {
        busy.value = true;
        failure.value = null;
        try {
            await tables.add(props.csv, written);
            emit('added', written, props.csv);
            open.value = false;
        }
        catch (error) {
            failure.value = messageOf(error);
        }
        finally {
            busy.value = false;
        }
        return;
    }
    if (isBlank(written)) {
        failure.value = BLANK;
        return;
    }
    failure.value = null;
    addBehind(written);
    open.value = false;
}

function remove(): void {
    void run([{ kind: 'delete', row: props.row! }]);
}

async function makeNote(column: TableColumn): Promise<void> {
    const changed = await run([{ kind: 'note', row: props.row!, column: column.name }]);
    if (changed?.notes[0] !== undefined) {
        emit('note', changed.notes[0]);
    }
}

async function run(changes: TableChange[]) {
    busy.value = true;
    failure.value = null;
    try {
        const changed = await tables.change(made.value!, changes);
        open.value = false;
        return changed;
    }
    catch (error) {
        confirming.value = false;
        failure.value = messageOf(error);
        return undefined;
    }
    finally {
        busy.value = false;
    }
}

function messageOf(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
}
</script>

<style scoped>
.field {
    margin-bottom: 12px;
}

.image {
    display: block;
    max-width: 100%;
    max-height: 240px;
    margin-top: 8px;
}

.row-actions {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 24px 0;
}

/* As wide whichever it says, for the buttons to stay where they are as the row is changed. */
.then {
    min-width: 6.5em;
}
</style>
