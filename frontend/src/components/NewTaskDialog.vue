<template>
    <!-- Closes like any dialog until something is typed; from then on only the editor's Cancel
         does, so a stray click, Escape or the phone's Back gesture cannot throw a draft away. As
         tall as the screen allows, like the editor in the task view, whose panes fill the height
         they are given rather than sizing to their content. -->
    <v-dialog
        ref="dialogRef"
        v-model="isOpen"
        v-bind:fullscreen="$vuetify.display.smAndDown"
        v-bind:persistent="editorRef?.isModified ?? false"
        max-width="1400"
        height="100%"
    >
        <v-progress-linear
            v-bind:active="writing"
            indeterminate
            absolute
            color="primary"
            style="z-index: 1;"
        ></v-progress-linear>
        <TaskEditorNext
            ref="editorRef"
            v-bind:task-path="taskPath"
            v-bind:known-tags="tasks.knownTags"
            v-bind:known-contacts="tasks.knownContacts"
            v-bind:writing="writing"
            v-bind:leaving="leaving"
            v-on:save="onSave"
            v-on:delete="onDelete"
            v-on:cancel="isOpen = false"
            v-on:change-parent="onChooseParent"
            v-on:add-subtask="onAddSubtask"
            v-on:quick-add="onQuickAdd"
        />
    </v-dialog>
    <!-- Only while the editor is open: the tree it lists is the whole task forest, which no page
         should rebuild on every sync for a dialog nobody has opened. A draft's parent is chosen,
         and the task made is moved, as in the task view's editor. -->
    <ParentSelectionDialog
        v-if="isOpen"
        v-model="parentDialogIsVisible"
        v-bind:mode="made === null ? 'choose' : 'move'"
        v-bind:parent="made === null ? placedUnder : tasks.parentOf(taskUuid)"
        v-bind:exclude="taskUuid"
        v-bind:task-title="madeTitle"
        v-bind:items="tasks.tree"
        v-on:choose="onParentChosen"
    />
    <!-- The task made, open here as in the task view's editor, takes its subtasks as that one does:
         in dialogs of their own over this one, which leave what is typed here as it is. -->
    <NewTaskDialog
        v-if="isOpen && made !== null"
        ref="subtaskDialogRef"
        v-model="subtaskDialogIsVisible"
        v-bind:initial-parent="taskUuid"
    />
    <QuickAddTasksDialog
        v-if="isOpen && made !== null"
        v-model="quickAddDialogIsVisible"
        v-bind:initial-parent="taskUuid"
    />
    <v-snackbar
        v-model="error"
        color="error"
        location="top"
        timeout="5000"
    >
        {{ errorText }}
    </v-snackbar>
    <v-snackbar
        v-model="successMessage"
        color="success"
        location="top"
        timeout="5000"
    >
        {{ successText }}
        <template v-slot:actions>
            <v-btn
                variant="text"
                v-on:click="openCreatedTask"
            >
                Open
            </v-btn>
        </template>
    </v-snackbar>
</template>

<script lang="ts" setup>
import { computed, nextTick, reactive, ref, watch, type Ref } from 'vue';
import { useRouter } from 'vue-router';

import ParentSelectionDialog from '@/components/ParentSelectionDialog.vue';
import QuickAddTasksDialog from '@/components/QuickAddTasksDialog.vue';
import TaskEditorNext from '@/components/TaskEditorNext.vue';
import type { VDialog } from 'vuetify/components';

import type { TaskWritten } from '@/api';
import { type Task, type UUID, draftText } from '@/task';
import { taskRoute, treeViewOf } from '@/task-route';
import { useFailureNotice } from '@/composables/failureNotice';
import { SavedUnlisted, useTasksStore } from '@/stores/tasks';

// Props
const props = defineProps<{
    // The task a draft starts under when the dialog opens, or `null` for the top.
    initialParent?: UUID | null;
}>();

// Composables
const router = useRouter();
const tasks = useTasksStore();

const isOpen = defineModel<boolean>({ required: true });

// Reactive states
const taskUuid = ref<UUID>(crypto.randomUUID());
// The task to create the new one under, or `null` for a root task. Each draft starts where the host
// says, which from the drawer is the root, until another is chosen.
const parent = ref<UUID | null>(null);
// The path Create made the task at, while the dialog stays open on it, or `null` for a draft not
// made yet. From then on the dialog is the task's editor, as the task view's is: a save changes it,
// Change Parent moves it, and Delete deletes it.
const made = ref<string | null>(null);
const parentDialogIsVisible = ref(false);
const subtaskDialogIsVisible = ref(false);
const quickAddDialogIsVisible = ref(false);
// The drafts being written, and the tasks made being moved or deleted, by UUID. Each can outlast the
// dialog it was started from: Cancel and Add again during one, and the next draft is open by the
// time it ends, holding what is being typed now.
const saving = reactive(new Set<UUID>());
const moving = reactive(new Set<UUID>());
const deleting = reactive(new Set<UUID>());
const error = ref(false);
const errorText = ref('');
const { tellFailure, isLeft } = useFailureNotice((message) => {
    errorText.value = message;
    error.value = true;
});
const successMessage = ref(false);
const successText = ref('');
const createdTaskUuid = ref<UUID | null>(null);
// The title the task made was last saved with, for `madeTitle`, and what the listing could not show
// of it, to say once the dialog closes on it.
const titleSaved = ref('');
let unlistedWhenClosed: SavedUnlisted | null = null;

// Template refs
const dialogRef = ref<InstanceType<typeof VDialog> | null>(null);
const editorRef = ref<InstanceType<typeof TaskEditorNext> | null>(null);
// The dialog of a subtask of the task made. Typed by what it exposes: the component is this one.
const subtaskDialogRef = ref<{ isModified: boolean; bounce: () => void } | null>(null);

// Computed properties
// The parent chosen, while the listing still holds it: one deleted meanwhile leaves the task at the
// root, which the editor's heading then says too.
const placedUnder = computed<UUID | null>(() => {
    return parent.value !== null && tasks.node(parent.value) !== undefined ? parent.value : null;
});

// Choosing another parent changes the path but not the UUID, which is what keeps the editor from
// starting the task afresh. Once made, the task is where the listing has it, which a move changes.
const taskPath = computed<string>(() => made.value === null
    ? tasks.pathUnder(placedUnder.value, taskUuid.value)
    : tasks.node(taskUuid.value)?.path ?? made.value);

// Whether the task made is leaving the path it is at, being moved or deleted, which holds back the
// dialogs opened over it as well (`openOver`).
const leaving = computed<boolean>(() => moving.has(taskUuid.value) || deleting.has(taskUuid.value));

// Whether the task open is being written, which holds back its saves, its moves and its deletion, as
// the editor's buttons show.
const writing = computed<boolean>(() => saving.has(taskUuid.value) || leaving.value);

// What the task made is called: as the listing has it, which a change made elsewhere since may
// have changed, or as it was last saved, where the listing does not hold it.
const madeTitle = computed<string>(() => tasks.node(taskUuid.value)?.title || titleSaved.value || 'Untitled');

// Whether a dialog opened from the editor is open over it. Each is drawn only while the editor is
// open, so closing the editor would take it away, with whatever is typed into it.
const covered = computed<boolean>(() => parentDialogIsVisible.value
    || subtaskDialogIsVisible.value
    || quickAddDialogIsVisible.value);

// Watchers
// Every opening is another task. The dialog drops the editor once closed, so the next one mounts
// afresh on the new path. Closing on a task it made says so, with the way to it, whichever way it
// closed: a draft made is said to be made as it closes. Not a task being deleted: it is about to be
// gone, and should its deletion fail, the error says so of it.
watch(isOpen, (open) => {
    if (open) {
        taskUuid.value = crypto.randomUUID();
        parent.value = props.initialParent ?? null;
        made.value = null;
        titleSaved.value = '';
        unlistedWhenClosed = null;
        return;
    }
    if (made.value !== null && !deleting.has(taskUuid.value)) {
        announce(taskUuid.value, madeTitle.value, unlistedWhenClosed);
    }
});

// The editor's button a dialog over it was opened from, to have focus again once that closes:
// Vuetify gives it back only to a dialog's own activator, and these open from the editor's events.
let focusInEditor: HTMLElement | null = null;
watch(() => subtaskDialogIsVisible.value || quickAddDialogIsVisible.value, async (open) => {
    const element = focusInEditor;
    if (open || element === null) {
        return;
    }
    focusInEditor = null;
    // A tick after the dialog closes, as Vuetify gives an activator its focus back.
    await nextTick();
    if (element.isConnected) {
        element.focus();
    }
});

// Methods
// Not while a save runs: it writes to the path it started with, and a parent chosen meanwhile would
// be dropped without a word. Nor while a move runs, nor over a task being deleted (`openOver`).
function onChooseParent(): void {
    if (!writing.value) {
        parentDialogIsVisible.value = true;
    }
}

async function onParentChosen(chosen: UUID | null): Promise<void> {
    if (made.value === null) {
        parent.value = chosen;
        return;
    }
    const id = taskUuid.value;
    const title = madeTitle.value;
    moving.add(id);
    try {
        await tasks.move(id, chosen);
    }
    catch (e) {
        tellFailure(`Could not move "${title}": ${e instanceof Error ? e.message : String(e)}`);
    }
    finally {
        moving.delete(id);
    }
}

// A draft is made, and the task made is changed, closing the dialog once written where that is
// asked for, and leaving it open on the task as saved otherwise, as the task view's editor does.
async function onSave(task: Task, close: boolean): Promise<void> {
    // The write and the sync after it take a moment, and a second press would write the task again.
    if (saving.has(task.uuid) || moving.has(task.uuid) || deleting.has(task.uuid)) {
        return;
    }
    saving.add(task.uuid);
    // As the store tells a new task from a change.
    const making = task.source === undefined;
    const path = taskPath.value;
    let written: TaskWritten | undefined;
    let unlisted: SavedUnlisted | null = null;
    try {
        written = await tasks.save(task, path);
    }
    catch (e) {
        if (!(e instanceof SavedUnlisted)) {
            // The editor stays open with what was typed, so it can be tried again, unless it was
            // closed while the save ran, which leaves this dialog to the next draft.
            const held = !isLeft() && isOpen.value && taskUuid.value === task.uuid;
            tellFailure(making
                ? `Failed to create task: ${e instanceof Error ? e.message : String(e)}`
                : `Could not save "${task.title}": ${e instanceof Error ? e.message : String(e)}`, held ? undefined : draftText(task));
            saving.delete(task.uuid);
            return;
        }
        // Written all the same, so it is not offered to be written again.
        unlisted = e;
        written = e.written;
    }
    // Only the draft that was saved: one opened since holds what is being typed now, and one closed
    // meanwhile shows nothing of the save but this.
    if (!isOpen.value || taskUuid.value !== task.uuid) {
        saving.delete(task.uuid);
        if (making) {
            announce(task.uuid, task.title, unlisted);
        }
        else if (unlisted !== null) {
            tellFailure(`Saved "${task.title}", but ${unlisted.message}`);
        }
        return;
    }
    if (making) {
        made.value = path;
    }
    titleSaved.value = task.title;
    // Closed as asked, unless something was typed while the save ran, which the editor left open
    // keeps, unsaved, as it does after a save that leaves it open; or unless a dialog was opened
    // over it meanwhile, which would go with it.
    if (close && !covered.value && !editorRef.value?.typedSince(task)) {
        saving.delete(task.uuid);
        unlistedWhenClosed = unlisted;
        isOpen.value = false;
        return;
    }
    if (unlisted !== null) {
        tellFailure(`${making ? 'Created' : 'Saved'} "${task.title}", but ${unlisted.message}`);
    }
    // Open still, on the note as written, which the editor reads again to count the next change
    // from. The progress bar runs until it has, and Change Parent waits for that.
    try {
        await editorRef.value?.saved(task, written);
    }
    catch (e) {
        // Written as asked, and read again only for the editor, which is gone with the view left.
        if (!isLeft()) {
            tellFailure(`${making ? 'Created' : 'Saved'} "${task.title}", but could not read it again: ${e instanceof Error ? e.message : String(e)}`);
        }
    }
    finally {
        saving.delete(task.uuid);
    }
}

async function onDelete(path: string, version: string): Promise<void> {
    // Not again while it runs, nor during a save or a move, as the editor's button says.
    if (writing.value) {
        return;
    }
    const id = taskUuid.value;
    const title = madeTitle.value;
    deleting.add(id);
    try {
        await tasks.remove(path, version);
    }
    catch (e) {
        tellFailure(`Could not delete "${title}": ${e instanceof Error ? e.message : String(e)}`);
        return;
    }
    finally {
        deleting.delete(id);
    }
    // Gone, so there is nothing made to say or open. Only from the dialog still open on it: one
    // closed meanwhile has nothing more to close, and one opened since holds another draft.
    if (isOpen.value && taskUuid.value === id) {
        made.value = null;
        isOpen.value = false;
    }
}

function onAddSubtask(): void {
    openOver(subtaskDialogIsVisible);
}

function onQuickAdd(): void {
    openOver(quickAddDialogIsVisible);
}

// Opens the dialog `visible` shows over the editor, which gives the focus back to the button it was
// opened from once it closes. Not over a task being moved or deleted, as the editor's buttons say: a
// subtask, or an outline of them, would be made under the path the task is leaving, and the editor
// closes once the task is gone, and would take the dialog away, to open again by itself with the
// next task made.
function openOver(visible: Ref<boolean>): void {
    if (leaving.value) {
        return;
    }
    const element = document.activeElement;
    focusInEditor = element instanceof HTMLElement ? element : null;
    visible.value = true;
}

// Says the task `id` was made, with a button to open it in the task view.
function announce(id: UUID, title: string, unlisted: SavedUnlisted | null): void {
    successText.value = unlisted === null
        ? `Task "${title}" created successfully!`
        : `Task "${title}" created, but ${unlisted.message}`;
    createdTaskUuid.value = id;
    successMessage.value = true;
}

function openCreatedTask(): void {
    if (createdTaskUuid.value !== null) {
        // In the saved search the task view's sidebar lists, which keeps it where it lists the task.
        router.push(taskRoute(createdTaskUuid.value, undefined, treeViewOf(router.currentRoute.value)));
    }
    successMessage.value = false;
}

// Expose
// For a host that a navigation may take the dialog away with: Vuetify keeps a draft from Back by
// itself, but not from a Back to an entry a replace made, such as the first one in a tab. A subtask's
// draft over the task made is one too, which the dialog on top shows is kept.
defineExpose({
    isModified: computed<boolean>(() => isOpen.value
        && ((editorRef.value?.isModified ?? false) || (subtaskDialogRef.value?.isModified ?? false))),
    bounce: (): void => {
        if (subtaskDialogRef.value?.isModified) {
            subtaskDialogRef.value.bounce();
        }
        else {
            dialogRef.value?.animateClick();
        }
    },
});
</script>
