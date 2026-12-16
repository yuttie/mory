// Vuetify field rules, as the task editor and the status fields check their fields: each returns
// true for a value that passes, or the message to show.

import { isWrittenTaskDate, taskInstant } from '@/urgency';

export const required = (msg: string) => (v: unknown) => (v != null && String(v).trim().length > 0) || msg;

// A task's date, or one its status carries, as moried takes it from the editor: written as one is
// written (`isWrittenTaskDate`), a bare date or a datetime carrying its offset, as the picker writes
// it, or `kept`, the value the task already held there. moried does not check one kept so: an
// untouched task date is not sent, and a status sent whole keeps a date the note's status of the
// same kind holds as written (`status_changes` in `backend/src/mcp/task_tools.rs`). Urgency, the
// alarms and the tools read one written without its offset in moried's zone, `zone`, so refusing it
// would leave the task unsavable over a date nobody touched; one no reader takes is refused even so,
// as the health page reports it. Empty passes: whether a date is needed is `required`'s to say.
export const taskDate = (kept: unknown, zone: string) => (value: unknown) =>
    !value
    || isWrittenTaskDate(value)
    || (value === kept && taskInstant(value, zone) !== undefined)
    || 'Use a valid YYYY-MM-DD date or a datetime with its UTC offset.';

export const range = (min: number, max: number, msg: string) => (v: unknown) =>
    (typeof v === 'number' && v >= min && v <= max) || msg;
