import { describe, expect, it } from 'vitest';

import { type Status, type Task, STATUS_KINDS, changeOf, draftText, hasFields, makeDefaultStatus, withoutBlanks } from '@/task';

function task(overrides: Partial<Task> = {}): Task {
    return {
        created_at: '2026-10-04 14:05:12+09:00',
        uuid: '00000000-0000-4000-8000-000000000000',
        title: 'Write the report',
        tags: ['work'],
        status: { kind: 'waiting', waiting_for: 'the figures', contact: 'Alice' },
        importance: 'medium',
        due_by: '2026-10-01',
        note: 'Some notes.\n',
        ...overrides,
    };
}

describe('changeOf', () => {
    it('asks for all a new task holds, and for nothing it leaves empty', () => {
        expect(changeOf(undefined, task({ alarms: { due_by: ['-1d 09:00'] }, estimate: '2h' }))).toEqual({
            title: 'Write the report',
            body: 'Some notes.\n',
            tags: ['work'],
            status: { kind: 'waiting', waiting_for: 'the figures', contact: 'Alice' },
            importance: 'medium',
            estimate: '2h',
            due_by: '2026-10-01',
            due_by_alarms: ['-1d 09:00'],
        });
        expect(changeOf(undefined, task({ tags: [], note: '', importance: undefined, due_by: undefined, status: { kind: 'todo' } })))
            .toEqual({ title: 'Write the report', status: { kind: 'todo' } });
    });

    it('asks for nothing of a task the editor left as it read it', () => {
        expect(changeOf(task(), task())).toEqual({});
        // A blank the form holds for a field the note leaves out is no change, and neither is the
        // order a status's fields are held in.
        const read = task({ status: { kind: 'waiting', contact: 'Alice', waiting_for: 'the figures' } });
        const held = task({ status: { kind: 'waiting', waiting_for: 'the figures', contact: 'Alice', expected_by: '' } as Status, lead_time: '', estimate: undefined });
        expect(changeOf(read, held)).toEqual({});
    });

    it('names only what differs', () => {
        expect(changeOf(task(), task({ title: 'Write the *report*', note: 'Other notes.\n', tags: ['work', 'q4'] })))
            .toEqual({ title: 'Write the *report*', body: 'Other notes.\n', tags: ['work', 'q4'] });
        expect(changeOf(task(), task({ estimate: '90m', importance: 'high', deadline: '2026-10-09' })))
            .toEqual({ estimate: '90m', importance: 'high', deadline: '2026-10-09' });
        expect(changeOf(task(), task({ note: '' }))).toEqual({ body: '' });
    });

    it('sends a status whole, without the fields left blank', () => {
        const held = task({ status: { kind: 'waiting', waiting_for: 'the figures', contact: ' ' } as Status });
        expect(changeOf(task(), held)).toEqual({ status: { kind: 'waiting', waiting_for: 'the figures' } });
        expect(changeOf(task(), task({ status: { kind: 'done', completed_at: '2026-10-02' } })))
            .toEqual({ status: { kind: 'done', completed_at: '2026-10-02' } });
        // A note in the task tree without a status is opened to be given one.
        expect(changeOf(task({ status: undefined }), task({ status: { kind: 'backlog' } }))).toEqual({ status: { kind: 'backlog' } });
        expect(() => changeOf(task(), task({ status: undefined }))).toThrow('A task is written with a status.');
    });

    it('names what was emptied to be cleared', () => {
        expect(changeOf(task({ lead_time: '2w', estimate: '2h' }), task({ importance: undefined, lead_time: '', due_by: '', estimate: '2h' })))
            .toEqual({ clear: ['importance', 'lead_time', 'due_by'] });
    });

    it('sets a date\'s alarms with the date, and clears them with it', () => {
        const rings = task({ alarms: { due_by: ['-1d 09:00'] } });
        expect(changeOf(task(), rings)).toEqual({ due_by_alarms: ['-1d 09:00'] });
        expect(changeOf(rings, task({ alarms: { due_by: [] } }))).toEqual({ due_by_alarms: [] });
        expect(changeOf(rings, task())).toEqual({ clear: ['due_by_alarms'] });
        expect(changeOf(rings, task({ due_by: undefined }))).toEqual({ clear: ['due_by', 'due_by_alarms'] });
        expect(changeOf(rings, rings)).toEqual({});
    });

    // They ring at nothing yet and have no box in the editor, but they are the note's.
    it('leaves the alarms of a date the note never gave', () => {
        const read = task({ alarms: { deadline: ['-1h'] } });
        expect(changeOf(read, task())).toEqual({});
        expect(changeOf(read, task({ deadline: '2026-10-09', alarms: { deadline: ['-2h'] } })))
            .toEqual({ deadline: '2026-10-09', deadline_alarms: ['-2h'] });
    });

    // Its field is empty in the editor and stands for nothing: the note keeps what it wrote.
    it('asks nothing of a key the editor does not read', () => {
        const unread = { tags: '"work"', estimate: '90', due_by: '20261001', alarms: '"-1h"', start_at: '20261001' };
        const read = task({ unread, tags: [], due_by: undefined, alarms: { due_by: ['-1h'] } });
        const held = task({ unread, tags: ['typed'], estimate: '2h', due_by: '2026-10-02', available_from: '2026-10-01', alarms: undefined });
        expect(changeOf(read, held)).toEqual({});
    });
});

describe('makeDefaultStatus', () => {
    // A datetime carries its offset, as `completed_at` always has.
    const stamp = expect.stringMatching(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);

    it('stamps Done and Canceled with the time they are switched to', () => {
        expect(makeDefaultStatus('done')).toEqual({ kind: 'done', completed_at: stamp });
        expect(makeDefaultStatus('canceled')).toEqual({ kind: 'canceled', canceled_at: stamp, cancel_reason: '' });
    });

    it('leaves what only the author can say empty', () => {
        expect(makeDefaultStatus('todo')).toEqual({ kind: 'todo' });
        expect(makeDefaultStatus('waiting')).toEqual({ kind: 'waiting', waiting_for: '' });
    });
});

describe('hasFields', () => {
    it('is true of the statuses that carry more than their kind', () => {
        expect(STATUS_KINDS.filter(hasFields)).toEqual(['waiting', 'blocked', 'on_hold', 'done', 'canceled']);
    });
});

describe('withoutBlanks', () => {
    it('leaves out an optional field left empty, however it came to be empty', () => {
        const cleared = { kind: 'waiting', waiting_for: 'Bob', expected_by: null, contact: '  ', follow_up_at: '' } as unknown as Status;
        expect(withoutBlanks(cleared)).toEqual({ kind: 'waiting', waiting_for: 'Bob' });
    });

    it('keeps every field that says something', () => {
        const done: Status = { kind: 'done', completed_at: '2026-09-27', completion_note: 'Shipped' };
        expect(withoutBlanks(done)).toEqual(done);
    });
});

describe('draftText', () => {
    it('holds every field of the editor, as a note would', () => {
        expect(draftText(task({ estimate: '3h', deadline: '2026-10-05 17:00:00+09:00', alarms: { deadline: ['-1d 18:00'] } }))).toBe([
            '---',
            'tags:',
            '    - work',
            'task:',
            '    status:',
            '        kind: waiting',
            '        waiting_for: the figures',
            '        contact: Alice',
            '    importance: medium',
            '    estimate: 3h',
            '    due_by: 2026-10-01',
            '    deadline: 2026-10-05 17:00:00+09:00',
            '    alarms:',
            '        deadline:',
            '            - -1d 18:00',
            '---',
            '',
            '# Write the report',
            '',
            'Some notes.',
            '',
        ].join('\n'));
    });

    it('leaves out what the editor held nothing of', () => {
        expect(draftText(task({ tags: [], status: { kind: 'todo' }, importance: undefined, due_by: undefined, note: '' })))
            .toBe('---\ntask:\n    status:\n        kind: todo\n---\n\n# Write the report\n\n');
    });
});
