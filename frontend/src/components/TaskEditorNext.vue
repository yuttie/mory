<template>
    <v-card
        ref="rootRef"
        class="task-editor-next d-flex flex-column flex-grow-1"
    >
        <v-form
            ref="formRef"
            v-model="uiValid"
            v-bind:disabled="loading"
            style="display: contents"
            v-on:submit.prevent="onSave(false)"
        >
            <v-card-title
                ref="headerRef"
                class="editor-header"
            >
                <div class="editor-heading">
                    <div class="editor-title">
                        <span>{{ isEdit ? 'Edit task' : getNewTaskTitle() }}</span>
                        <v-btn
                            v-if="isEdit"
                            v-bind:to="{ name: 'Note', params: { path: taskPath.split('/') } }"
                            target="_blank"
                            title="Open as note"
                            aria-label="Open as note"
                            variant="plain"
                            size="small"
                            icon
                        >
                            <v-icon>{{ mdiPencilBoxOutline }}</v-icon>
                        </v-btn>
                    </div>
                    <div class="editor-actions">
                        <!-- Every host draws the editor in a dialog, which a phone shows full
                             screen, with no scrim to click and no Escape to press. -->
                        <v-btn
                            variant="text"
                            v-bind:aria-label="cancelLabel"
                            v-bind:title="cancelLabel"
                            v-bind:icon="$vuetify.display.smAndDown"
                            v-on:click="onCancel"
                        >
                            <v-icon>{{ mdiClose }}</v-icon>
                            <span v-if="$vuetify.display.mdAndUp">{{ cancelLabel }}</span>
                        </v-btn>
                        <!-- A new task has no file to move yet, so its parent is chosen rather than
                             changed: the host decides where the task will be written. Hidden until
                             the task has loaded, which is what tells the two apart. -->
                        <v-btn
                            v-if="!loading && !error"
                            variant="text"
                            color="primary"
                            v-bind:aria-label="parentActionLabel"
                            v-bind:title="parentActionLabel"
                            v-bind:disabled="writing"
                            v-bind:icon="$vuetify.display.smAndDown"
                            v-on:click="onChangeParent"
                        >
                            <v-icon v-bind:class="{ 'mr-1': $vuetify.display.mdAndUp }">
                                {{ mdiFileTreeOutline }}
                            </v-icon>
                            <span v-if="$vuetify.display.mdAndUp">{{ parentActionLabel }}</span>
                        </v-btn>
                        <!-- As from the task's row in the tree, and the view's Quick add: the host
                             starts the subtasks in a dialog of its own, and what is typed here
                             stays as it is. A phone has no room for both beside the rest, and
                             neither is used while writing, so there they wait in a menu, with
                             Delete, which leaves the room to the two saves. -->
                        <template v-if="isEdit && !$vuetify.display.xs">
                            <v-btn
                                variant="text"
                                color="primary"
                                aria-label="Add Subtask"
                                title="Add Subtask"
                                v-bind:disabled="leaving"
                                v-bind:icon="$vuetify.display.smAndDown"
                                v-on:click="onAddSubtask"
                            >
                                <v-icon v-bind:class="{ 'mr-1': $vuetify.display.mdAndUp }">
                                    {{ mdiPlus }}
                                </v-icon>
                                <span v-if="$vuetify.display.mdAndUp">Add Subtask</span>
                            </v-btn>
                            <v-btn
                                variant="text"
                                color="primary"
                                aria-label="Quick Add"
                                title="Quick Add"
                                v-bind:disabled="leaving"
                                v-bind:icon="$vuetify.display.smAndDown"
                                v-on:click="onQuickAdd"
                            >
                                <v-icon v-bind:class="{ 'mr-1': $vuetify.display.mdAndUp }">
                                    {{ mdiFormatListChecks }}
                                </v-icon>
                                <span v-if="$vuetify.display.mdAndUp">Quick Add</span>
                            </v-btn>
                        </template>
                        <v-menu
                            v-else-if="isEdit"
                            location="bottom end"
                        >
                            <template v-slot:activator="{ props: menuProps }">
                                <v-btn
                                    v-bind="menuProps"
                                    variant="text"
                                    color="primary"
                                    aria-label="More"
                                    title="More"
                                    icon
                                >
                                    <v-icon>{{ mdiDotsVertical }}</v-icon>
                                </v-btn>
                            </template>
                            <v-list>
                                <v-list-item
                                    title="Add Subtask"
                                    v-bind:prepend-icon="mdiPlus"
                                    v-bind:disabled="leaving"
                                    v-on:click="onAddSubtask"
                                />
                                <v-list-item
                                    title="Quick Add"
                                    v-bind:prepend-icon="mdiFormatListChecks"
                                    v-bind:disabled="leaving"
                                    v-on:click="onQuickAdd"
                                />
                                <v-list-item
                                    title="Delete"
                                    base-color="error"
                                    v-bind:prepend-icon="mdiDelete"
                                    v-bind:disabled="writing"
                                    v-on:click="onDelete"
                                />
                            </v-list>
                        </v-menu>
                        <v-btn
                            v-if="isEdit && !$vuetify.display.xs"
                            color="error"
                            variant="text"
                            aria-label="Delete"
                            title="Delete"
                            v-bind:disabled="writing"
                            v-bind:icon="$vuetify.display.smAndDown"
                            v-on:click="onDelete"
                        >
                            <v-icon>{{ mdiDelete }}</v-icon>
                            <span v-if="$vuetify.display.mdAndUp">Delete</span>
                        </v-btn>
                        <!-- Two saves, the same in every host: one leaves the editor open on the task
                             as saved, for the next change, and one closes it once the task is
                             written. Most edits end with their save, while a new task is often made
                             first and filled in after, so each is a press away. The first is the
                             form's own, which Enter in a field and Ctrl+S press, as Ctrl+S saves a
                             note; Ctrl+Enter presses the second.

                             With nothing changed there is nothing to save. A new task is unchanged
                             only while its title is empty, which the title's rule refuses already,
                             so this never holds back a Create. Nor while the task is read, as from
                             where a move put it: the form is counted against no task meanwhile, and
                             a save would write it as a new one, over whatever else the note holds. -->
                        <v-btn
                            v-bind:disabled="!canSave"
                            type="submit"
                            variant="tonal"
                            color="primary"
                            v-bind:aria-label="saveLabel"
                            v-bind:title="`${saveLabel} (Ctrl+S)`"
                            v-bind:icon="$vuetify.display.smAndDown"
                        >
                            <v-icon v-bind:class="{ 'mr-1': $vuetify.display.mdAndUp }">
                                {{ mdiContentSave }}
                            </v-icon>
                            <span v-if="$vuetify.display.mdAndUp">{{ saveLabel }}</span>
                        </v-btn>
                        <v-btn
                            v-bind:disabled="!canSave"
                            color="primary"
                            v-bind:aria-label="saveAndCloseLabel"
                            v-bind:title="`${saveAndCloseLabel} (Ctrl+Enter)`"
                            v-bind:icon="$vuetify.display.smAndDown"
                            v-on:click="onSave(true)"
                        >
                            <v-icon v-bind:class="{ 'mr-1': $vuetify.display.mdAndUp }">
                                {{ mdiContentSaveCheck }}
                            </v-icon>
                            <span v-if="$vuetify.display.mdAndUp">{{ saveAndCloseLabel }}</span>
                        </v-btn>
                    </div>
                </div>
                <div class="editor-overview">
                    <v-chip
                        size="small"
                        class="overview-chip"
                    >
                        Urgency: {{ URGENCY_LABEL[derivedUrgency.level] }}
                    </v-chip>
                    <v-chip
                        v-if="!derivedUrgency.actionable"
                        size="small"
                        color="info"
                        class="overview-chip"
                    >
                        Not yet actionable
                    </v-chip>
                    <div
                        v-if="derivedProgress !== undefined"
                        class="header-progress"
                    >
                        <v-icon size="small">
                            {{ mdiPercent }}
                        </v-icon>
                        <div class="header-progress-value">
                            <span class="text-caption">{{ Math.round(derivedProgress) }}% of leaves done</span>
                            <v-progress-linear
                                v-bind:model-value="derivedProgress"
                                v-bind:aria-label="`${Math.round(derivedProgress)}% of leaves done`"
                                color="green"
                                height="4"
                                rounded
                            />
                        </div>
                    </div>
                    <!-- The assessment is advice, read now and then rather than while writing, so it
                         waits behind its score instead of taking a pane beside the note. Its note
                         suggestions are added from inside it, so a click there leaves it open. It
                         keeps Tab to itself: drawn outside the editor's dialog, it would otherwise
                         lose Tab to the dialog's trap, which sent it back to the dialog's first
                         button before it reached a suggestion. -->
                    <v-menu
                        v-if="(taskAssessment || assessmentLoading) && form.title.length >= 3"
                        ref="assessmentMenu"
                        v-bind:close-on-content-click="false"
                        v-bind:max-height="assessmentMaxHeight"
                        v-bind:viewport-margin="MENU_MARGIN"
                        location="bottom"
                        retain-focus
                        v-on:update:model-value="fitAssessment"
                    >
                        <template v-slot:activator="{ props: activator }">
                            <!-- Named outright: the menu points the chip at its content with
                                 aria-owns, so a name drawn from the chip's content took in the
                                 whole assessment while it was open. Its arrow sets it apart from
                                 the chips beside it, which open nothing, where no pointer hovers. -->
                            <v-chip
                                v-bind="activator"
                                v-bind:aria-label="assessmentLabel"
                                v-bind:append-icon="mdiMenuDown"
                                size="small"
                                class="overview-chip"
                                role="button"
                            >
                                <!-- The chip keeps its size while the assessment reloads, which it
                                     does on every pause in typing the title: rewrapped, the row
                                     moved the field being typed in. So the last score stays, a
                                     spinning icon takes the lightbulb's place, and the first score
                                     is held a place of the same width. -->
                                <v-icon
                                    v-bind:icon="assessmentLoading ? mdiLoading : mdiLightbulbOnOutline"
                                    v-bind:class="{ 'assessment-loading': assessmentLoading }"
                                    start
                                />
                                <!-- Where the buttons above drop their labels, the lightbulb says
                                     what the score is, so on a phone the chip fits beside the
                                     progress bar rather than on a row of its own. -->
                                <span v-if="$vuetify.display.mdAndUp">Assessment:&nbsp;</span>
                                <span class="assessment-score"><span>{{ assessmentScore }}</span></span>
                            </v-chip>
                        </template>
                        <v-card
                            max-width="360"
                            class="assessment pa-3"
                        >
                            <v-card-subtitle class="pa-0 pb-2">
                                <v-icon class="mr-1">{{ mdiLightbulbOnOutline }}</v-icon>
                                Task Assessment
                                <v-progress-circular
                                    v-if="assessmentLoading"
                                    indeterminate
                                    size="16"
                                    width="2"
                                    class="ml-2"
                                ></v-progress-circular>
                            </v-card-subtitle>
                            <div v-if="taskAssessment">
                                <div class="d-flex align-center mb-2">
                                    <span class="text-caption mr-2">Quality Score:</span>
                                    <!-- Inert: read-only, its ten half-stars still took Tab and
                                         twenty "Rating x of 5" names, beside a score said in
                                         words already. -->
                                    <v-rating
                                        v-bind:model-value="taskAssessment.quality_score / 2"
                                        inert
                                        readonly
                                        length="5"
                                        half-increments
                                        color="amber"
                                    ></v-rating>
                                    <span class="text-caption ml-1">({{ taskAssessment.quality_score.toFixed(1) }}/10)</span>
                                </div>
                                <p class="text-caption mb-2" v-if="taskAssessment.feedback">
                                    {{ taskAssessment.feedback }}
                                </p>
                                <div v-if="taskAssessment.suggestions.length > 0">
                                    <p class="text-caption font-weight-bold mb-1">Suggestions:</p>
                                    <ul class="text-caption">
                                        <li v-for="(suggestion, index) in taskAssessment.suggestions" v-bind:key="index">
                                            {{ suggestion }}
                                        </li>
                                    </ul>
                                </div>
                                <div v-if="taskAssessment.note_suggestions && taskAssessment.note_suggestions.length > 0" class="mt-3">
                                    <p class="text-caption font-weight-bold mb-1">
                                        Note Suggestions:
                                        <span class="font-weight-normal">(click + to add to note)</span>
                                    </p>
                                    <div class="note-suggestions">
                                        <div
                                            v-for="(suggestion, index) in taskAssessment.note_suggestions"
                                            v-bind:key="'note-' + index"
                                            class="note-suggestion-item"
                                        >
                                            <div class="d-flex align-center">
                                                <span class="text-caption flex-grow-1">{{ suggestion }}</span>
                                                <!-- The note an added suggestion goes into lies
                                                     behind the menu, or off a phone's screen, so
                                                     the button says it was added, and is named by
                                                     its suggestion among the others alike. -->
                                                <v-icon-btn
                                                    v-bind:icon="inNote(suggestion) ? mdiCheck : mdiPlus"
                                                    v-bind:aria-label="`${inNote(suggestion) ? 'In the note' : 'Add to note'}: ${suggestion}`"
                                                    v-bind:aria-disabled="inNote(suggestion)"
                                                    v-bind:title="inNote(suggestion) ? 'In the note' : 'Add to note'"
                                                    variant="text"
                                                    class="ml-1"
                                                    color="primary"
                                                    v-on:click="addNoteContent(suggestion)"
                                                ></v-icon-btn>
                                            </div>
                                        </div>
                                    </div>
                                </div>
                            </div>
                        </v-card>
                    </v-menu>
                </div>
            </v-card-title>
            <v-alert
                v-if="error"
                type="error"
                variant="outlined"
                class="mx-4"
            >
                {{ String(error) }}
            </v-alert>
            <v-alert
                v-if="!error && unreadSummary"
                v-bind:type="unreadChanged ? 'error' : 'warning'"
                variant="outlined"
                class="mx-4"
            >
                {{ unreadChanged ?? `Kept as written, since the editor does not read them: ${unreadSummary}. Change them in the note.` }}
            </v-alert>
            <v-alert
                v-if="!error && statusMissing"
                type="info"
                variant="outlined"
                class="mx-4"
            >
                This note has no task status yet. The task tree draws it as Backlog; saving writes the status chosen here.
            </v-alert>
            <!-- The editor holds a task as its title and then its note, so what comes first has no
                 field: without a word here it would be text the note holds and the editor hides. -->
            <v-alert
                v-if="!error && task?.beforeTitle"
                type="info"
                variant="outlined"
                class="mx-4"
            >
                This note holds text before its title, which the editor does not show. Saving keeps it as it is; open it as a note to see or change it.
            </v-alert>
            <v-card-text
                class="controls"
                style="flex: 1 1 0; min-height: 0;"
            >
                <div class="props-pane pr-3">
                    <!-- Title -->
                    <v-textarea
                        v-model="form.title"
                        v-bind:rules="[required('Title is required.')]"
                        label="Title"
                        autofocus
                        auto-grow
                        rows="1"
                        required
                        v-on:update:model-value="onTitleInput"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiFormatHeader1 }}</v-icon>
                        </template>
                    </v-textarea>
                    <!-- Tags -->
                    <v-combobox
                        v-model="form.tags"
                        v-bind:items="tagItems"
                        v-bind:return-object="false"
                        label="Tags"
                        multiple
                        chips
                        clearable
                        hide-selected
                    >
                        <template v-slot:chip="{ item, props: chipProps }">
                            <v-chip
                                v-bind="chipProps"
                                label
                                closable
                                v-on:click:close="form.tags = form.tags.filter((t) => t !== item.value)"
                            >
                                <span>{{ item.value }}</span>
                            </v-chip>
                        </template>
                        <template v-slot:prepend>
                            <v-icon>{{ mdiTagMultipleOutline }}</v-icon>
                        </template>
                    </v-combobox>
                    <!-- Status. The lock is in the field's append slot rather than beside the
                         input, where a row centring the two centred it on the field and the space
                         kept under it for a message together. The slot is as tall as the field
                         alone, and Vuetify centres what it holds. -->
                    <v-select
                        v-model="selectedKind"
                        v-bind:items="statusOptions"
                        v-bind:error-messages="statusGateError ? [statusGateError] : []"
                        label="Status"
                        item-title="label"
                        item-value="kind"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiTrafficLightOutline }}</v-icon>
                        </template>
                        <template v-slot:append>
                            <v-icon-btn
                                v-bind:icon="statusOptionRestricted ? mdiLock : mdiLockOpenVariant"
                                v-bind:title="statusOptionRestricted ? 'Show all statuses' : 'Show only the statuses this task can move to'"
                                v-bind:active="statusOptionRestricted ? undefined : true"
                                v-on:click="statusOptionRestricted = !statusOptionRestricted"
                                v-on:keydown="keepKeyFromStatusSelect"
                            ></v-icon-btn>
                        </template>
                    </v-select>
                    <!-- Status-specific fields -->
                    <TaskStatusFields
                        v-model="form.status"
                        v-bind:kept="initialForm.status"
                        v-bind:known-contacts="knownContacts"
                        class="under-field"
                    />
                    <v-select
                        v-model="form.importance"
                        v-bind:items="['low', 'medium', 'high']"
                        clearable
                        label="Importance (unrated if empty)"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiFlagOutline }}</v-icon>
                        </template>
                    </v-select>
                    <v-text-field
                        v-model="form.lead_time"
                        label="Lead time"
                        hint="How far ahead of its date the task wants starting, in days or weeks."
                        v-bind:placeholder="`${defaultLeadTime}d (resolved default)`"
                        persistent-placeholder
                        v-bind:rules="[leadTimeRule]"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiTimerSand }}</v-icon>
                        </template>
                    </v-text-field>
                    <v-text-field
                        v-model="form.estimate"
                        label="Estimate"
                        hint="How long the work left takes: 3h, 90m or 1h 30m. A day's plan is filled with it."
                        v-bind:placeholder="`${defaultEstimate} (resolved default)`"
                        persistent-placeholder
                        v-bind:rules="[estimateRule]"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiClockOutline }}</v-icon>
                        </template>
                    </v-text-field>
                    <v-alert
                        v-if="derivedUrgency.short_window"
                        type="warning"
                        class="mb-3"
                    >
                        Window shorter than lead time
                    </v-alert>
                    <!-- Start date -->
                    <DateSelector
                        v-bind:model-value="form.available_from"
                        v-on:update:model-value="form.available_from = $event ?? ''"
                        v-bind:rules="[() => taskDateRule('available_from')]"
                        label="Available from"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiCalendarOutline }}</v-icon>
                        </template>
                    </DateSelector>
                    <!-- Due date. Set, it has its alarms under it, so it keeps no empty row for a
                         message between the two: the alarms would sit nearer the next date than
                         their own. Empty, the row is the space before the next field. -->
                    <DateSelector
                        v-bind:model-value="form.due_by"
                        v-bind:hide-details="form.due_by === '' ? false : 'auto'"
                        v-on:update:model-value="form.due_by = $event ?? ''"
                        v-bind:rules="[() => taskDateRule('due_by')]"
                        label="Due date (soft target)"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiCalendarOutline }}</v-icon>
                        </template>
                    </DateSelector>
                    <InheritableAlarms
                        v-if="form.due_by !== ''"
                        v-model="form.due_by_alarms"
                        v-bind:fallback="calendars.effectiveAlarmDefaults.dueBy"
                        class="under-field"
                    ></InheritableAlarms>
                    <!-- Deadline, kept as the due date is. -->
                    <DateSelector
                        v-bind:model-value="form.deadline"
                        v-bind:hide-details="form.deadline === '' ? false : 'auto'"
                        v-on:update:model-value="form.deadline = $event ?? ''"
                        v-bind:rules="[() => taskDateRule('deadline')]"
                        label="Deadline (hard cutoff)"
                    >
                        <template v-slot:prepend>
                            <v-icon>{{ mdiCalendarOutline }}</v-icon>
                        </template>
                    </DateSelector>
                    <InheritableAlarms
                        v-if="form.deadline !== ''"
                        v-model="form.deadline_alarms"
                        v-bind:fallback="calendars.effectiveAlarmDefaults.deadline"
                        class="under-field"
                    ></InheritableAlarms>
                    <v-alert v-for="problem of Object.values(plans.errors)" v-bind:key="problem" type="warning">{{ problem }}</v-alert>
                    <v-list-subheader>Planned days</v-list-subheader>
                    <div v-if="plannedDays.length === 0">No planned days</div>
                    <ul><li v-for="date of plannedDays" v-bind:key="date">{{ date }}</li></ul>
                </div>
                <div class="note-pane flex-grow-1 pl-3">
                    <!-- Note -->
                    <div class="d-flex align-center mb-1">
                        <v-label>
                            <v-icon class="mr-1">
                                {{ mdiNoteTextOutline }}
                            </v-icon>
                            Note
                        </v-label>
                        <v-spacer />
                        <v-btn-toggle
                            v-model="notePanes"
                            mandatory
                            color="primary"
                        >
                            <v-btn
                                value="viewer"
                                icon
                                title="Viewer"
                            >
                                <v-icon>{{ mdiFileDocument }}</v-icon>
                            </v-btn>
                            <v-btn
                                value="both"
                                icon
                                title="Editor and viewer"
                            >
                                <v-icon>{{ mdiFileDocumentEdit }}</v-icon>
                            </v-btn>
                            <v-btn
                                value="editor"
                                icon
                                title="Editor"
                            >
                                <v-icon>{{ mdiPencil }}</v-icon>
                            </v-btn>
                        </v-btn-toggle>
                    </div>
                    <EditableViewer
                        v-model="form.note"
                        v-bind:text-id="noteTextId"
                        v-bind:path="taskPath"
                        v-bind:editor-visible="notePanes !== 'viewer'"
                        v-bind:viewer-visible="notePanes !== 'editor'"
                        v-bind:lock-scroll="lockScroll"
                        class="border"
                    />
                </div>
            </v-card-text>
        </v-form>
    </v-card>
</template>

<script lang="ts" setup>
import { ref, reactive, computed, watch, toRef, nextTick, onMounted, onUnmounted, type ComponentPublicInstance } from 'vue';
import type { VMenu } from 'vuetify/components';

import {
    mdiCalendarOutline,
    mdiCheck,
    mdiClose,
    mdiContentSave,
    mdiContentSaveCheck,
    mdiDelete,
    mdiDotsVertical,
    mdiFileDocument,
    mdiFileDocumentEdit,
    mdiFileTreeOutline,
    mdiFlagOutline,
    mdiFormatHeader1,
    mdiFormatListChecks,
    mdiLightbulbOnOutline,
    mdiLoading,
    mdiMenuDown,
    mdiLock,
    mdiLockOpenVariant,
    mdiNoteTextOutline,
    mdiPencil,
    mdiPencilBoxOutline,
    mdiPercent,
    mdiPlus,
    mdiTagMultipleOutline,
    mdiTimerSand,
    mdiClockOutline,
    mdiTrafficLightOutline,
} from '@mdi/js';

import { assessTask, type TaskAssessmentResponse, type TaskWritten } from '@/api';

import { alarmProblems, sameTaskAlarms, taskAlarmsToWrite } from '@/alarms';
import EditableViewer from '@/components/EditableViewer.vue';
import InheritableAlarms from '@/components/InheritableAlarms.vue';
import { extractFileUuid, taskOfNote } from '@/api/task';
import type { EditorKey, UUID, Task, Status, StatusKind, WaitingStatus, BlockedStatus, OnHoldStatus, DoneStatus, CanceledStatus } from '@/task';
import { STATUS_LABEL, nextOptions, makeDefaultStatus, canTransition, withoutBlanks } from '@/task';
import type { TaskNode } from '@/task-forest';
import { useFetchTask } from '@/composables/fetchTask';
import { useLocalStorage } from '@/composables/localStorage';
import { useConfigValue } from '@/config';
import { required, taskDate } from '@/rules';
import { isSaveAndCloseKey, isSaveKey, useShortcuts } from '@/keyboard';
import { useCalendarsStore } from '@/stores/calendars';

import { estimateMinutes, formatEstimate, resolvedEstimate } from '@/estimate';
import { leadTimeDays, resolvedLeadTime, urgencyOf, URGENCY_LABEL, type Importance } from '@/urgency';
import { useTasksStore } from '@/stores/tasks';
import { useTaskSettingsStore } from '@/stores/taskSettings';
import { useZoneStore } from '@/stores/zone';
import { useTaskAssessmentStore } from '@/stores/taskAssessment';
import { usePlansStore } from '@/stores/plans';

type EditableTask = {
    title: string;
    tags: string[];
    status: Status;
    importance: Importance | null;
    lead_time: string;
    estimate: string;
    available_from: string;
    due_by: string;
    deadline: string;
    // When each date rings: `null` is the default from the settings, which the note does not
    // mention, and a list, even an empty one, is the task's own.
    due_by_alarms: string[] | null;
    deadline_alarms: string[] | null;
    note: string;
};

// Props
const props = defineProps<{
    taskPath: string;
    knownTags: [string, number][];
    knownContacts: [string, number][];
    // Set while the host writes the task: a save the editor emitted, a move, or a deletion. It
    // refuses a save, a move and a deletion until then, which the buttons show rather than take a
    // press and drop it. A deletion names the version the form counts from and the path the task is
    // at, which a save and a move leave behind, and one write during another would be refused as of
    // a task changed, moved or gone elsewhere.
    writing?: boolean;
    // Set while the host moves or deletes the task, which holds back what would be started under it
    // too: a subtask, or an outline of them, is made under the path the listing has the task at,
    // which a move leaves before the listing shows it, and a deletion leaves nothing to be made
    // under. Neither waits for a save, after which the task is still where it was.
    leaving?: boolean;
}>();
const pathRef = toRef(props, 'taskPath');

// Composables
const { task, loading, error, reread } = useFetchTask(pathRef);
const calendars = useCalendarsStore();
const tasks = useTasksStore();
const settings = useTaskSettingsStore();
const zones = useZoneStore();
const assessmentPrompt = useTaskAssessmentStore();
const derivedProgress = computed(() => tasks.progress(uuid.value));
const defaultLeadTime = computed(() => resolvedLeadTime({}, form.tags, settings.settings));
const derivedUrgency = computed(() => tasks.urgency(uuid.value, urgencyOf(form, form.tags, settings.settings, tasks.now, zones.zone), form.status.kind));
const plans = usePlansStore();
const plannedDays = computed(() => plans.plannedDays(uuid.value));
const defaultEstimate = computed(() => formatEstimate(resolvedEstimate(undefined, form.tags, settings.planning).minutes));
const estimateRule = (value: string) => !value?.trim() || estimateMinutes(value) !== undefined || 'Use hours and minutes, such as 3h, 90m or 1h 30m.';
const leadTimeRule = (value: string) => !value?.trim() || leadTimeDays(value) !== undefined || 'Use whole days or weeks, such as 14d or 2w.';
const taskDateRule = (key: 'available_from' | 'due_by' | 'deadline') => taskDate(initialForm.value[key], zones.zone)(form[key]);

// Emits
const emit = defineEmits<{
    // With whether to close once it is written, or stay open on the task as saved.
    (e: 'save', value: Task, close: boolean): void;
    // With the version the form was read as, so that a task changed since is not deleted unseen,
    // or `absent` for one read without a version, which moried refuses as it refuses its save.
    (e: 'delete', path: string, version: string): void;
    (e: 'cancel'): void;
    (e: 'change-parent'): void;
    (e: 'add-subtask'): void;
    (e: 'quick-add'): void;
}>();

// Reactive states
const form = reactive<EditableTask>({
    title: '',
    tags: [],
    // A new task starts in the backlog: To do is a commitment the author makes by moving it there.
    status: { kind: 'backlog' },
    importance: null,
    lead_time: '',
    estimate: '',
    available_from: '',
    due_by: '',
    deadline: '',
    due_by_alarms: null,
    deadline_alarms: null,
    note: '',
});
// Counts the tasks the form has been filled from, for undo in the note to stay within one.
const noteTextId = ref(0);
const uiValid = ref(true);
// The path of the task the form was last filled from, which tells a move of that task from a
// switch to another.
let filledFrom: string | null = null;
// Whether a save of this editor's own has landed on the task the form was filled from. Cancel then
// has nothing to undo while nothing is typed since, and reads as Close (`cancelLabel`): after Create
// above all, it would read as taking back the task just made.
const savedHere = ref(false);
const statusOptionRestricted = ref(true);
// What the editor last gave its host to save, and whether the status was unlocked for it, for
// `saved` to tell its own save from one an earlier editor gave.
let emitted: { task: Task; unlocked: boolean } | null = null;
// The ETag of the note the form counts from, which a save is checked against, and that note, which
// a save names what differs from. Kept apart from the task read, which after a save can be a change
// that landed since rather than the save itself, or, where the read failed, the note before it.
let formEtag: string | undefined;
let formSource: string | undefined;
// Kept across tasks and visits, as one way of working with notes rather than a property of a task.
const notePanes = useLocalStorage<'viewer' | 'both' | 'editor'>('task-editor-note-panes', 'both');
const lockScroll = useConfigValue('lock-scroll', false);

// Task assessment data
const taskAssessment = ref<TaskAssessmentResponse | null>(null);
const assessmentLoading = ref(false);
let assessmentTimeout: number | null = null;
// Counts the assessments asked for and the tasks opened, for one overtaken to be dropped: it is of
// another task, or of this one as it no longer reads. Nothing is lost with it, as each task is
// assessed again when it is opened.
let latestAssessment = 0;
const assessmentMaxHeight = ref<number>();
// The room Vuetify keeps clear of each edge of the window, given to the assessment's menu here
// because its cap counts it too.
const MENU_MARGIN = 12;
const headerObserver = new ResizeObserver(() => fitAssessment());

// Template refs
const rootRef = ref<ComponentPublicInstance | null>(null);
const formRef = ref<any>(null);
const headerRef = ref<ComponentPublicInstance | null>(null);
const assessmentMenu = ref<InstanceType<typeof VMenu> | null>(null);

// Computed properties
const uuid = computed<UUID>(() => extractFileUuid(props.taskPath));

const isEdit = computed<boolean>(() => !!task.value);

const parentActionLabel = computed<string>(() => isEdit.value ? 'Change Parent' : 'Choose Parent');

const saveLabel = computed<string>(() => isEdit.value ? 'Save' : 'Create');
const saveAndCloseLabel = computed<string>(() => `${saveLabel.value} & Close`);

const assessmentScore = computed<string>(() => taskAssessment.value
    ? `${taskAssessment.value.quality_score.toFixed(1)}/10`
    : '–/10');

const assessmentLabel = computed<string>(() => {
    if (!taskAssessment.value) {
        return 'Task assessment: loading';
    }
    const score = `Task assessment: ${taskAssessment.value.quality_score.toFixed(1)} out of 10`;
    return assessmentLoading.value ? `${score}, updating` : score;
});

// The task this one sits under, for a new task's heading, worked out from the path so that a new
// task has one before the listing holds it.
const parentTask = computed<TaskNode | undefined>(() => tasks.parentAt(props.taskPath));

// The titles above this task, root first, for its assessment. Untitled ones are left out: the
// backend takes the titles as strings and refuses the whole request over a null.
const ancestorTitles = computed<string[]>(() => {
    const parent = parentTask.value;
    if (parent === undefined) {
        return [];
    }
    return [...tasks.ancestorsOf(parent.uuid), parent]
        .map((node) => node.title)
        .filter((title): title is string => Boolean(title));
});

// The form as the task `t` fills it, or as a new task starts it.
function formOf(t: Task | null | undefined): EditableTask {
    if (!t) {
        return {
            title: '',
            tags: [],
            status: { kind: 'backlog' },
            importance: null,
            lead_time: '',
            estimate: '',
            available_from: '',
            due_by: '',
            deadline: '',
            due_by_alarms: null,
            deadline_alarms: null,
            note: '',
        };
    }
    return {
        title: t.title ?? '',
        tags: Array.isArray(t.tags) ? [...t.tags] : [],
        status: (t.status === undefined || t.status === null) ? { kind: 'backlog' } : { ...t.status },
        importance: t.importance ?? null,
        lead_time: t.lead_time ?? '',
        estimate: t.estimate ?? '',
        available_from: t.available_from ?? '',
        due_by: t.due_by ?? '',
        deadline: t.deadline ?? '',
        due_by_alarms: t.alarms?.due_by ? [...t.alarms.due_by] : null,
        deadline_alarms: t.alarms?.deadline ? [...t.alarms.deadline] : null,
        note: t.note ?? '',
    };
}

const initialForm = computed<EditableTask>(() => formOf(task.value));

const statusOptions = computed<{ kind: StatusKind, label: string }[]>(() => {
    const allowed = statusOptionRestricted.value ? nextOptions(initialForm.value.status.kind) : [...Object.keys(STATUS_LABEL)];
    const opts = [initialForm.value.status.kind, ...allowed] as StatusKind[];
    const items = Array.from(new Set(opts))
        .map((k) => { return { kind: k, label: STATUS_LABEL[k] }; });
    return items;
});

const selectedKind = computed<StatusKind>({
    get: () => form.status.kind,
    set: (k) => {
        if (k === form.status.kind) {
            return;
        }
        form.status = makeDefaultStatus(k);
    },
});

// The lock sits inside the Status select, which listens for keys on the whole of it: Enter or Space
// on the lock would open the menu rather than press the lock, an arrow would open it too, and a
// letter would pick the status it starts. Escape, Tab and keys held with Ctrl or Meta go on, since
// the dialog closes on Escape and the editor saves on Ctrl+S and Ctrl+Enter, all listening on the
// window.
function keepKeyFromStatusSelect(e: KeyboardEvent): void {
    if (e.key === 'Escape' || e.key === 'Tab' || e.ctrlKey || e.metaKey) {
        return;
    }
    e.stopPropagation();
}

const statusGateError = computed<string | undefined>(() => {
    const from = initialForm.value.status;
    const to = form.status.kind;
    // Unlocking offers every status, so it has to lift the gate too: otherwise a status it offers,
    // such as In progress back to To do, is one the form can never save.
    if (!statusOptionRestricted.value || canTransition(from.kind, to)) {
        return undefined;
    }
    else {
        return `Cannot move from ${STATUS_LABEL[from.kind]} to ${STATUS_LABEL[to]}.`;
    }
});

// An alarm that is not one would be dropped by moried, so the task is not saved with it: the box
// names it. Only the lists that would be written are checked.
const alarmsInvalid = computed<boolean>(() => Object.values(taskAlarmsToWrite(form))
    .some((list) => alarmProblems(list).length > 0));

const tagItems = computed<{ title: string; value: string; }[]>(() =>
    props.knownTags.map(([tag, count]) => {
        return {
            title: `${tag} (${count})`,
            value: tag,
        };
    })
);

const isModified = computed<boolean>(() => differs(form, initialForm.value));

// A task read without a status (`readStatus`) is shown as Backlog, which the note does not say: it
// has that to save even before anything is changed. Not a draft, though: closing the editor on it
// loses nothing typed.
const statusMissing = computed<boolean>(() => !!task.value && task.value.status === undefined);
const hasChanges = computed<boolean>(() => statusMissing.value || isModified.value);

// The keys the note holds in a shape the editor does not read (`unreadEditorKeys`). Their fields
// start empty and the save keeps them as written, so a change to one of those fields could not be
// saved without losing what the note says there: it is refused rather than dropped.
const UNREAD_FIELDS: Record<EditorKey, (form: EditableTask) => unknown> = {
    tags: (f) => f.tags,
    importance: (f) => f.importance,
    lead_time: (f) => f.lead_time,
    estimate: (f) => f.estimate,
    available_from: (f) => f.available_from,
    start_at: (f) => f.available_from,
    due_by: (f) => f.due_by,
    deadline: (f) => f.deadline,
    alarms: (f) => [f.due_by_alarms, f.deadline_alarms],
};

const unreadKeys = computed<EditorKey[]>(() => Object.keys(task.value?.unread ?? {}) as EditorKey[]);

const unreadSummary = computed<string>(() => unreadKeys.value
    .map((key) => `${key} ${task.value?.unread?.[key]}`)
    .join(', '));

const unreadChanged = computed<string | undefined>(() => {
    const changed = unreadKeys.value.filter((key) =>
        JSON.stringify(UNREAD_FIELDS[key](form)) !== JSON.stringify(UNREAD_FIELDS[key](initialForm.value)));
    return changed.length === 0
        ? undefined
        : `${changed.join(', ')} cannot be saved from here: the note writes ${changed.map((key) => `${key} ${task.value?.unread?.[key]}`).join(', ')}, which the editor does not read, and saving would replace it. Undo the change, or fix it in the note.`;
});

// Close once the editor has saved and nothing is typed since; Cancel while there is something
// typed for it to drop, before a save as after one.
const cancelLabel = computed<string>(() => savedHere.value && !hasChanges.value ? 'Close' : 'Cancel');

// Whether the saves are offered, which `onSave` checks again with the form's rules run.
const canSave = computed<boolean>(() => !props.writing && !loading.value && hasChanges.value
    && !statusGateError.value && !unreadChanged.value && !alarmsInvalid.value && uiValid.value);

// Watchers
watch(
    task,
    (newTask, oldTask) => {
        // If both old and new task values are undefined/null,
        // we're switching parents during new task creation - preserve form
        if ((newTask === null || newTask === undefined) &&
            (oldTask === null || oldTask === undefined)) {
            return; // Don't reset the form
        }
        // The same note read again after a save, which `saved` settles: a new task's first read
        // too, which `saved` counts the form as filled from before it reads the note.
        if (newTask && filledFrom === props.taskPath) {
            return;
        }
        // A task moved under another parent is read again from its new path, but it is the same
        // note, so the form keeps what has been typed into it. Change Parent and a drop in the tree
        // both move the task being edited, or one above it.
        if (filledFrom !== null && filledFrom !== props.taskPath && extractFileUuid(filledFrom) === uuid.value) {
            if (newTask) {
                filledFrom = props.taskPath;
            }
            return;
        }

        resetFromTask(newTask);
    },
    { immediate: true },
);

// A new task moved under another parent keeps its UUID, and the watcher above keeps what has been
// typed. A new UUID is another new task, from Add pressed while one was open, and starts afresh.
watch(uuid, () => {
    if (!task.value) {
        resetFromTask(task.value);
    }
});

// Lifecycle hooks
onMounted(() => {
    window.addEventListener('beforeunload', onBeforeunload);
    window.addEventListener('resize', fitAssessment);
    headerObserver.observe(headerRef.value!.$el);
    // The default alarms are shown beside a date's own, and live in the calendar configuration.
    // Without it they read as the built-in ones, which is only wrong until it has loaded.
    void plans.loadAll().catch(() => undefined);
    void settings.load();
    calendars.ensureLoaded().catch(() => undefined);
});

onUnmounted(() => {
    window.removeEventListener('beforeunload', onBeforeunload);
    window.removeEventListener('resize', fitAssessment);
    headerObserver.disconnect();
    if (assessmentTimeout) {
        clearTimeout(assessmentTimeout);
    }
});

useShortcuts(onKeydown, () => rootRef.value?.$el);

// Methods
function getNewTaskTitle(): string {
    if (parentTask.value?.title) {
        return `New subtask of "${parentTask.value.title}"`;
    } else {
        return 'New task';
    }
}

function resetFromTask(t?: Task | undefined | null): void {
    // Clear task assessment when switching tasks
    latestAssessment += 1;
    taskAssessment.value = null;
    assessmentLoading.value = false;
    if (assessmentTimeout) {
        clearTimeout(assessmentTimeout);
        assessmentTimeout = null;
    }
    // Unlocking is an exception for one edit, which the next task the editor is reused for may not
    // inherit. A saved edit is locked again by `saved`.
    statusOptionRestricted.value = true;
    filledFrom = t ? props.taskPath : null;
    savedHere.value = false;
    emitted = null;
    formEtag = t?.etag;
    formSource = t?.source;
    noteTextId.value += 1;
    Object.assign(form, formOf(t));

    // Automatically assess the task for existing tasks
    if (t && form.title && form.title.length >= 3) {
        performTaskAssessment(form.title);
    }
}

// The host has saved `written` and the editor stays open on it: the note is read again, for the
// next change to count from. The form takes the note as read, with the title trimmed as the save
// trimmed it, unless something was typed while the save ran, which it keeps. The assessment stays:
// it was of what the form holds. A `written` this editor did not give came from one closed while
// it saved; this one opened since, on the note as it was before the save landed, and its form
// takes the saved note too, unless something has been typed into it.
//
// The form counts from the note its own save wrote, as moried gave it back, whatever the read then
// finds: a change landing between the two is refused by the next save rather than put back, and a
// read that fails leaves the next save to go ahead, naming what differs from the note written,
// once the form has taken that note in as it does with something typed. A form left on another
// editor's save keeps counting from the note before it.
async function saved(written: Task, writtenNote?: TaskWritten): Promise<void> {
    const own = emitted?.task === written ? emitted : null;
    emitted = null;
    if (own) {
        savedHere.value = true;
    }
    const base = initialForm.value;
    if (own && writtenNote !== undefined) {
        formEtag = writtenNote.version;
        formSource = writtenNote.content;
    }
    // A new task, now made: the editor stays open on it as on any task saved, and the note it reads
    // is the one the form was saved as, not another to fill the form from afresh.
    if (own && filledFrom === null) {
        filledFrom = props.taskPath;
    }
    let landed: boolean;
    try {
        landed = await reread();
    }
    catch (error) {
        // The note written can hold a change made elsewhere, which the form, left as the save
        // found it, would send back on the next save as the reader's own.
        if (own && writtenNote !== undefined) {
            await takeWhatWasNotTyped(written, writtenNote);
        }
        throw error;
    }
    if (!landed) {
        return;
    }
    if (own && writtenNote === undefined) {
        formEtag = task.value?.etag;
        formSource = task.value?.source;
    }
    if (own ? formTypedSince(written) : differs(form, base)) {
        if (own && writtenNote !== undefined) {
            await takeWhatWasNotTyped(written, writtenNote);
        }
        return;
    }
    // Locked again only for the edit it was unlocked for, not by an unlock while the save ran.
    if (own?.unlocked) {
        statusOptionRestricted.value = true;
    }
    Object.assign(form, formOf(task.value));
    formEtag = task.value?.etag;
    formSource = task.value?.source;
}

// The form, typed into while its save ran, takes what the note written holds wherever it still
// holds what was saved. moried makes a save of the note as it stands where what the save changes
// is as the editor read it (`reads_alike`), so the note written can hold a change made elsewhere
// meanwhile -- a status set on a board -- which the form, showing the note as it was read, would
// send back as the reader's own on the next save, undoing it unseen.
//
// What was typed into a field the save did not change was made of what the field held when the
// save was made, not of what the note written holds there. Where the two differ, the field was
// changed elsewhere, and the save, which did not set it, did not weigh that: the next save names
// the version the save was made of, for moried to weigh it there and refuse it, as it would have
// refused the field typed before the save, rather than make it over a change nobody here has seen.
async function takeWhatWasNotTyped(saved: Task, written: TaskWritten): Promise<void> {
    const asSaved = formOf(saved);
    const left = formOf(await taskOfNote(props.taskPath, written.content, written.version));
    const madeOf = saved.source === undefined ? undefined : formOf(await taskOfNote(props.taskPath, saved.source, saved.etag));
    let typedOverElsewhere = false;
    for (const key of Object.keys(left) as (keyof EditableTask)[]) {
        if (!differs({ ...asSaved, [key]: form[key] }, asSaved)) {
            Object.assign(form, { [key]: left[key] });
        }
        else if (madeOf !== undefined && !differs({ ...madeOf, [key]: asSaved[key] }, madeOf) && differs({ ...madeOf, [key]: left[key] }, madeOf)) {
            typedOverElsewhere = true;
        }
    }
    if (typedOverElsewhere) {
        formEtag = saved.etag;
    }
}

function onBeforeunload(e: any) {
    if (isModified.value) {
        // Cancel the event
        e.preventDefault();
        e.returnValue = '';  // Chrome requires returnValue to be set
    }
    else {
        delete e['returnValue'];  // This guarantees the browser unload happens
    }
}

// Whether the form holds what the save of `written`, which the editor gave its host, does not:
// something typed while that save ran. As the save would read the form, so a blank it trims away is
// no change.
function formTypedSince(written: Task): boolean {
    return differs(formOf(taskOf(written)), formOf(written));
}

// Whether something was typed while the save of `written` ran, into the form or into a field that
// holds it until the field lets go, as a tag or an alarm being typed is held (`commitTyping`). A
// host closing the editor once the save is written asks this first: closing would throw what was
// typed away, which the editor left open keeps for the next save.
function typedSince(written: Task): boolean {
    return formTypedSince(written) || holdsTyping();
}

// Whether a field of several values holds text not yet taken in as one, which it takes on Enter or
// once it loses the focus. A field of one value takes its text as it is typed. The text is in the
// field's own input; the hidden one beside it holds the values taken.
function holdsTyping(): boolean {
    const root: Element | undefined = rootRef.value?.$el;
    return [...root?.querySelectorAll<HTMLInputElement>('.v-combobox--multiple input:not([type="hidden"])') ?? []]
        .some((input) => input.value.trim() !== '');
}

// Ctrl+S saves, as it saves a note, and Ctrl+Enter saves and closes. Shortcuts of the dialog the
// editor is drawn in rather than keys listened for on the editor: a click between the fields leaves
// the focus on the dialog around the editor, and a date picker or the assessment is drawn outside
// it. Taken from the browser even with nothing to save, whose Ctrl+S would only save the page, and
// from the note's plain editor, where Ctrl+Enter would start a line.
function onKeydown(e: KeyboardEvent): void {
    const close = isSaveAndCloseKey(e);
    if (!close && !isSaveKey(e)) {
        return;
    }
    e.preventDefault();
    void commitTyping().then(() => onSave(close));
}

// A tag or an alarm being typed is held in its field until the field loses the focus, as it does to
// a click on Save: Ctrl+S or Ctrl+Enter would otherwise save without it, or find nothing to save.
// The focus goes to the dialog around the editor rather than nowhere, which a field showing its
// suggestions takes back, and then returns.
async function commitTyping(): Promise<void> {
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || focused.closest('.v-combobox') === null) {
        return;
    }
    const around = rootRef.value?.$el.closest('.v-overlay__content');
    if (around instanceof HTMLElement) {
        around.focus({ preventScroll: true });
    }
    else {
        focused.blur();
    }
    await nextTick();
    focused.focus({ preventScroll: true });
}

// Save/Delete
async function onSave(close: boolean): Promise<void> {
    // Check validation results (async and returns { valid } in Vuetify 3)
    const result = await formRef.value?.validate?.();  // Runs Vuetify rules
    if (props.writing || loading.value || !hasChanges.value || !result?.valid || statusGateError.value || unreadChanged.value || alarmsInvalid.value) {
        return;
    }
    emitted = { task: taskOf(task.value), unlocked: !statusOptionRestricted.value };
    emit('save', emitted.task, close);
}

// The task the form holds, as a change of the note it counts from.
function taskOf(base: Task | null | undefined): Task {
    const alarms = taskAlarmsToWrite(form);
    return {
        source: formSource,
        etag: formEtag,
        created_at: base?.created_at,
        uuid: uuid.value,
        // One line: the title is written as the note's `# ` heading, and a line after that would
        // be read back as the start of the note.
        title: form.title.replace(/\s*\n\s*/g, ' ').trim(),
        tags: [...form.tags],
        status: withoutBlanks(form.status),
        importance: form.importance ?? undefined,
        ...(form.lead_time.trim() ? { lead_time: form.lead_time.trim() } : {}),
        ...(form.estimate.trim() ? { estimate: form.estimate.trim() } : {}),
        ...(form.available_from !== '' ? { available_from: form.available_from } : {}),
        ...(form.due_by !== '' ? { due_by: form.due_by } : {}),
        ...(form.deadline !== '' ? { deadline: form.deadline } : {}),
        ...(Object.keys(alarms).length > 0 ? { alarms } : {}),
        ...(base?.beforeTitle ? { beforeTitle: base.beforeTitle } : {}),
        ...(base?.unread ? { unread: base.unread } : {}),
        note: form.note,
    };
}

function onDelete(): void {
    // The menu's item takes no pointer while disabled, but still a click sent to it.
    if (!isEdit.value || props.writing) {
        return;
    }
    emit('delete', props.taskPath, formEtag ?? 'absent');
}

function onCancel(): void {
    emit('cancel');
}

function onChangeParent(): void {
    emit('change-parent');
}

// Not while disabled, as `onDelete`: the menu's item still takes a click sent to it.
function onAddSubtask(): void {
    if (!props.leaving) {
        emit('add-subtask');
    }
}

function onQuickAdd(): void {
    if (!props.leaving) {
        emit('quick-add');
    }
}

// Helper functions for comparison
function differs(a: EditableTask, b: EditableTask): boolean {
    return (
        a.title !== b.title ||
        !arraysEqual(a.tags, b.tags) ||
        !statusEqual(a.status, b.status) ||
        a.importance !== b.importance ||
        a.lead_time !== b.lead_time ||
        a.estimate !== b.estimate ||
        a.available_from !== b.available_from ||
        a.due_by !== b.due_by ||
        a.deadline !== b.deadline ||
        !sameTaskAlarms(taskAlarmsToWrite(a), taskAlarmsToWrite(b)) ||
        a.note !== b.note
    );
}

function arraysEqual<T>(a: T[], b: T[]): boolean {
    if (a.length !== b.length) { return false; }
    return a.every((val, index) => val === b[index]);
}

function statusEqual(a: Status, b: Status): boolean {
    if (a.kind !== b.kind) { return false; }

    switch (a.kind) {
        case 'backlog':
        case 'todo':
        case 'in_progress':
            return true; // These only have 'kind' property
        case 'waiting':
            return a.waiting_for === (b as WaitingStatus).waiting_for &&
                   a.expected_by === (b as WaitingStatus).expected_by &&
                   a.contact === (b as WaitingStatus).contact &&
                   a.follow_up_at === (b as WaitingStatus).follow_up_at;
        case 'blocked':
            return a.blocked_by === (b as BlockedStatus).blocked_by;
        case 'on_hold':
            return a.hold_reason === (b as OnHoldStatus).hold_reason &&
                   a.review_at === (b as OnHoldStatus).review_at;
        case 'done':
            return a.completed_at === (b as DoneStatus).completed_at &&
                   a.completion_note === (b as DoneStatus).completion_note;
        case 'canceled':
            return a.canceled_at === (b as CanceledStatus).canceled_at &&
                   a.cancel_reason === (b as CanceledStatus).cancel_reason;
        default:
            return false;
    }
}

// Task assessment functions
async function performTaskAssessment(title: string) {
    const asked = ++latestAssessment;
    if (!title || title.length < 3) {
        taskAssessment.value = null;
        assessmentLoading.value = false;
        return;
    }

    assessmentLoading.value = true;

    try {
        const taskForAssessment = {
            title: title,
            tags: form.tags || [],
            status: form.status,
            importance: form.importance ?? undefined,
            available_from: form.available_from,
            due_by: form.due_by,
            deadline: form.deadline,
            note: form.note,
        };
        const instructions = await assessmentPrompt.current();
        if (asked !== latestAssessment) {
            return;
        }
        const response = await assessTask(taskForAssessment, ancestorTitles.value, instructions);
        if (asked === latestAssessment) {
            taskAssessment.value = response;
        }
    } catch (error) {
        console.warn('Failed to assess task:', error);
        if (asked === latestAssessment) {
            taskAssessment.value = null;
        }
    } finally {
        if (asked === latestAssessment) {
            assessmentLoading.value = false;
        }
    }
}

function onTitleInput() {
    // Clear existing timeout
    if (assessmentTimeout) {
        clearTimeout(assessmentTimeout);
    }

    // Set a new timeout to assess after user stops typing
    assessmentTimeout = setTimeout(() => {
        performTaskAssessment(form.title);
    }, 1000);
}

// Vuetify shifts a menu taller than the room below its activator up over the activator rather than
// shortening it, so a long assessment would cover the chip that opened it. Capped at the larger room
// above or below the chip, it scrolls there instead, flipping above where there is more room. An open
// menu is placed again as the window or the chip resizes, with the cap it was given, so the cap is
// measured whenever the menu opens or closes, the window resizes, or the header does: the chip moves
// without resizing when the row above it rewraps.
function fitAssessment(): void {
    // Read from the menu: the activator props already carry Vuetify's ref to the chip, which a
    // template ref would replace.
    const chip = assessmentMenu.value?.activatorEl;
    if (!chip) {
        return;
    }
    const { top, bottom } = chip.getBoundingClientRect();
    assessmentMaxHeight.value = Math.max(top, document.documentElement.clientHeight - bottom) - MENU_MARGIN;
}

// A suggestion goes into the note as it is, so finding it there is how its button knows it was
// added, and knows again once it has been edited away.
function inNote(suggestion: string): boolean {
    return form.note.includes(suggestion);
}

function addNoteContent(suggestion: string) {
    // The menu stays open after an addition, so a second press is likely, and would add it twice.
    if (inNote(suggestion)) {
        return;
    }
    let currentNote = form.note;
    if (currentNote.trim() === '') {
        form.note = suggestion;
    } else {
        // Add suggestion as a new paragraph
        while (!currentNote.endsWith('\n\n')) {
            currentNote += '\n';
        }
        form.note = currentNote + suggestion;
    }
}

// Expose
// For a host that may close the editor: a draft with something typed in it is worth keeping open.
// And for one that keeps it open on a task it has saved.
defineExpose({
    isModified,
    saved,
    typedSince,
});
</script>

<style scoped lang="scss">
.task-editor-next {
    flex: 1 1 0;
    height: 100%;
}

.controls {
    display: flex;
    flex-direction: row;
}

.editor-header {
    flex-shrink: 0;
    white-space: normal;
}

.editor-heading,
.editor-title,
.editor-actions,
.editor-overview {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
}

.editor-title {
    min-width: 0;
    overflow-wrap: anywhere;
}

.editor-actions {
    margin-left: auto;
}

.editor-overview {
    margin-top: 8px;
    column-gap: 20px;
    font-size: 14px;
    line-height: 1.4;
}

.overview-chip {
    font-size: 12px;
}

.header-progress {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1 1 160px;
    max-width: 220px;
    min-width: 0;

    > .v-icon {
        opacity: var(--v-medium-emphasis-opacity);
    }

    .header-progress-value {
        flex: 1 1 0;
        min-width: 0;
    }
}

// The widths are of the content, with the pane's padding added outside them. Vuetify's reset has
// every element inherit its box-sizing, though, so each field inside would take content-box too and
// grow its padding outside its 40px minimum: a compact field came out 56px tall. Restore it on the
// children, which is where the inheritance starts again.
.props-pane {
    box-sizing: content-box;

    > * {
        box-sizing: border-box;
    }
}

.props-pane {
    max-width: 350px;
    overflow-y: auto;
}

// What belongs to the field above it, such as a date's alarms, starts where that field's box does,
// past its icon, so the column of icons marks where each field begins and the rest reads as part of
// the field before it.
.under-field {
    margin-inline-start: var(--mory-field-prepend-width);
}

// Sized from zero rather than from its content: the editor's lines and the rendered note are wider
// than the textarea was, and would squeeze the fields beside them.
.note-pane {
    display: flex;
    flex-direction: column;
    flex-basis: 0;
    min-width: 0;
}

@media (max-width: 1263px) { /* lg breakpoint in Vuetify 2 */
    .controls {
        display: block;
        overflow-y: auto;
    }

    .props-pane,
    .note-pane {
        max-width: unset;
        overflow: hidden;
        flex: 1 0 0;
    }

    // Stacked below the fields, the pane has no height to fill, and the editor and viewer each
    // scroll within the one they are given.
    .note-pane {
        height: 80dvh;
    }
}

.date-list {
    column-width: 6em;
    column-gap: 1em;
}

.date-list > li {
    break-inside: avoid;
    -webkit-column-break-inside: avoid;
    padding-inline-start: 0.1em;
}

// As wide as any score, so the first score takes the room its placeholder held: a perfect score,
// laid hidden under it, measures that in whichever font draws it. An em count held a lesser one in
// Roboto but not in DejaVu Sans, which Firefox draws where Roboto is missing. Nor is a lesser score
// the measure of the rest: Roboto's tabular 6 and 8 are a font unit wider than its other figures,
// which Firefox, rounding each glyph to 1/60px, draws 1/60px wider.
.assessment-score {
    display: inline-grid;
    font-variant-numeric: tabular-nums;

    > span,
    &::after {
        grid-area: 1 / 1;
    }

    &::after {
        content: '10.0/10';
        visibility: hidden;
    }
}

.assessment-loading {
    animation: assessment-loading 1s linear infinite;
}

@keyframes assessment-loading {
    to {
        transform: rotate(360deg);
    }
}

.assessment {
    .text-caption {
        line-height: 1.4;
    }

    ul {
        margin-left: 16px;
        margin-bottom: 0;
    }

    .note-suggestions {
        .note-suggestion-item {
            padding: 4px 0;
            // The theme's, as the menu floats over the page in a dark theme too, where a fixed
            // light grey drew bright rules.
            border-bottom: 1px solid rgba(var(--v-border-color), var(--v-border-opacity));

            &:last-child {
                border-bottom: none;
            }

            .text-caption {
                line-height: 1.3;
            }
        }
    }
}
</style>
