import { describe, expect, it } from 'vitest';

import { frontmatterProblems } from '@/frontmatter-problems';

const present = { zone: 'Asia/Tokyo', today: '2026-12-23', now: '2026-12-23 14:20:05' };
const note = { path: 'a.md', categories: new Map([['meeting', {}]]) };
const task = { path: '.tasks/00000001-0000-4000-8000-000000000000.md' };

// Each problem as the text it marks and what it says of it.
function marked(frontmatter: string, of: Parameters<typeof frontmatterProblems>[1] = note): string[] {
    const text = `---\n${frontmatter}\n---\n\n# A\n`;
    return frontmatterProblems(text, of, present).map(({ from, to, line, severity, message }) =>
        `${line} ${severity === 'warning' ? '?' : '!'} [${text.slice(from, to)}] ${message}`);
}

const event = (...lines: string[]) => ['events:', '  A:', '    start: 2026-12-23 10:00:00+09:00', ...lines.map((line) => `    ${line}`)].join('\n');

describe('frontmatterProblems', () => {
    it('finds none in a note without frontmatter, with none in it, or without mistakes', () => {
        expect(frontmatterProblems('# A\n', note, present)).toEqual([]);
        expect(marked('')).toEqual([]);
        expect(marked('# Nothing yet')).toEqual([]);
        expect(marked(event('end: +1h', 'category: meeting', 'repeat:', '  freq: weekly', '  byday: [wed]', 'alarms: [-10m]'))).toEqual([]);
        expect(marked('created_at: 2026-10-04 14:05:12+09:00\ntags: [a]\ntask:\n  status:\n    kind: todo\n  due_by: 2026-12-24', task)).toEqual([]);
    });

    it('marks what is not YAML where it goes wrong', () => {
        const [first] = marked('tags: [a\nevents:');
        expect(first).toMatch(/^3 ! /);
        // Found at the end of the frontmatter, which is the line of the fence after it.
        expect(marked('tags: [work, home')).toEqual(['2 ! [home] Flow sequence in block collection must be sufficiently indented and end with a ]']);
        expect(marked('tags: "work\n')).toEqual(['2 ! ["work] Missing closing "quote']);
        expect(marked('tags: [a]\ntags: [b]')).toEqual(['3 ! [tags] Map keys must be unique']);
        expect(marked('just words')).toEqual(['2 ! [just words] The frontmatter must be a mapping: a key, a colon and its value on each line.']);
        // A full-width space is a letter to YAML, and shows no mark of its own.
        expect(marked('tags: \u3000')).toEqual(['2 ! [tags] tags: must be array']);
        expect(marked('\u3000')).toEqual(['2 ! [\u3000] The frontmatter must be a mapping: a key, a colon and its value on each line.']);
    });

    it('marks an opening fence with none to close it, but not a rule across a note\'s top', () => {
        expect(frontmatterProblems('---\ntags: [a]\n\n# A\n', note, present)).toEqual([
            { from: 0, to: 3, line: 1, severity: 'error', message: 'The frontmatter has no --- line to end it, so nothing reads it.' },
        ]);
        expect(frontmatterProblems('---\ntable:\n  fields:\n    day: date\n\n# A\n', note, present)).toHaveLength(1);
        expect(frontmatterProblems('---\nWords.\n\n# A\n', note, present)).toEqual([]);
    });

    it('marks each value the schema refuses', () => {
        expect(marked('created_at: today')).toEqual(['2 ! [today] created_at: is not in the form it should be: "today"']);
        expect(marked('tags: a')).toEqual(['2 ! [a] tags: must be array']);
        expect(marked('tags:\n  - a\n  - 2026')).toEqual(['4 ! [2026] tags: must be string']);
        expect(marked(event('repeat: weekly'))).toEqual(['5 ! [weekly] repeat: must be object']);
        expect(marked(event('repeat:'))).toEqual(['5 ! [repeat] repeat: must be object']);
        expect(marked(event('repeat: { freq: fortnightly }'))).toEqual(['5 ! [fortnightly] freq: must be one of daily, weekly, monthly, yearly']);
        expect(marked(event('alarms: [-10m, 10m]'))).toEqual(['5 ! [10m] alarms: is not in the form it should be, such as -10m or -1h: "10m"']);
        expect(marked('task:\n  status:\n    kind: finished', task)).toEqual(['4 ! [finished] kind: must be one of backlog, todo, in_progress, waiting, blocked, on_hold, done, canceled']);
    });

    // `fixtures/calendar/configurations.yaml` holds the two readers to each other.
    it('takes for text what moried does', () => {
        expect(marked('tags: [007, 1e400]')).toEqual([]);
        expect(marked(event('note: 0123'))).toEqual([]);
        expect(marked('tags: [0b101, 7]')).toEqual(['2 ! [0b101] tags: must be string', '2 ! [7] tags: must be string']);
    });

    it('marks the key where that is the mistake, or where nothing is written to mark', () => {
        expect(marked('task:\n  status:\n    kind: todo\n  owner: me', task)).toEqual(['5 ! [owner] task: must not have owner']);
        expect(marked('task:\n  status:\n    kind: done', task)).toEqual(['3 ! [status] status: must have required property \'completed_at\'']);
        expect(marked('events:\n  A:\n    color: red')).toEqual(['3 ! [A] A: must have one of start, instances, times']);
        expect(marked(event('exclusions: [2026-12-30]'))).toEqual(['5 ! [exclusions] A: must have property repeat when property exclusions is present']);
        expect(marked('events:\n  a/b~c:\n    start: 5')).toEqual(['4 ! [5] start: must be string']);
    });

    it('says each of several mistakes at one place, and one mistake once', () => {
        expect(marked('task:\n  status:\n    kind: canceled', task)).toEqual([
            '3 ! [status] status: must have required property \'canceled_at\'',
            '3 ! [status] status: must have required property \'cancel_reason\'',
        ]);
        expect(marked(event('repeat: { until: 2027-01-01, count: 3 }'))).toEqual([
            '5 ! [repeat] repeat: must not have both until and count',
            '5 ! [repeat] repeat: must have required property \'freq\'',
        ]);
        // To the schema, to urgency and to the calendar alike.
        expect(marked('task:\n  status:\n    kind: todo\n  due_by: 5', task)).toEqual(['5 ! [5] due_by: must be string']);
        expect(marked('events:\n  A:\n    end: soon\n    times:\n      - start: 2026-12-24\n      - start: 2026-12-25')).toHaveLength(1);
    });

    it('marks the first line of an item, not all of it', () => {
        expect(marked('events:\n  A:\n    instances:\n      - end: +1h\n        note: a')).toEqual(['5 ! [end] instances: must have required property \'start\'']);
    });

    it('marks what the calendar refuses', () => {
        expect(marked('events:\n  A:\n    start: tomorrow')).toEqual(['4 ! [tomorrow] Invalid start "tomorrow" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00']);
        expect(marked(event('end: later'))).toEqual(['5 ! [later] Invalid end "later" of "A". Write it as +1h, +90m, +2d, 12:00 or 2026-12-24 12:00:00+09:00']);
        expect(marked(event('category: metting'))).toEqual(['5 ! [metting] Invalid category "metting" of "A". Did you mean meeting?']);
        expect(marked(event('category: party'))).toEqual(['5 ! [party] Invalid category "party" of "A"']);
        expect(marked(event('category: metting'), { path: 'a.md' })).toEqual([]);
        expect(marked(event('repeat:', '  freq: weekly', '  until: 2026-01-01'))[0]).toMatch(/^5 ! \[repeat\] The rule of "A": until "2026-01-01" is before start/);
        expect(marked(event('repeat:', '  freq: weekly', 'exclusions:', '  - 2026-12-31 10:00:00+09:00'))).toEqual(['8 ! [2026-12-31 10:00:00+09:00] The rule of "A" has no occurrence at "2026-12-31 10:00:00+09:00"']);
        expect(marked(event('repeat:', '  freq: weekly', 'exclusions:', '  - soon'))).toEqual(['8 ! [soon] Invalid exclusions "soon" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00']);
        // A day the rule does have, in a spelling the calendar does not read.
        expect(marked(event('repeat:', '  freq: weekly', 'exclusions:', '  - 2026-12-30+09:00'))).toEqual(['8 ! [2026-12-30+09:00] Invalid exclusions "2026-12-30+09:00" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00']);
        expect(marked(event('repeat:', '  freq: weekly', 'overrides:', '  - at: 2026-12-31', '    name: b'))).toEqual(['8 ! [2026-12-31] The rule of "A" has no occurrence at "2026-12-31"']);
    });

    it('marks an event whose list has no occurrence in it', () => {
        expect(marked('events:\n  A:\n    instances: []')).toEqual([
            '3 ! [A] Invalid start "(missing)" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00',
        ]);
        expect(marked(event('instances: []'))).toEqual([]);
        // Of one with an item that says no start, the schema has said so.
        expect(marked('events:\n  A:\n    instances: [{ end: 11:00 }]')).toEqual(["4 ! [end] instances: must have required property 'start'"]);
    });

    // What moried says on the health page of the text itself, whatever its keys mean.
    it('marks what some reader does not take of the fences and the keys', () => {
        const says = (text: string, at: { path: string } = note) => frontmatterProblems(text, at, present)
            .map(({ from, to, line, message }) => `${line} [${text.slice(from, to)}] ${message.replace(/[,:].*/s, '')}`);
        expect(says('---  \ntags: 5\n---\n')).toEqual([
            '1 [---  ] The opening `---` has blanks after it',
            '2 [5] tags',
        ]);
        // What comes after the dots is another document, and neither reads.
        expect(says('---\ntags: 5\n...\n\nText\n\n---\n')).toEqual([
            '2 [5] tags',
            '3 [...] The frontmatter ends with `...`',
        ]);
        expect(says('---\ntags: [a]\n...\n\n# A\n')).toEqual(['3 [...] The frontmatter ends with `...`']);
        // Nothing else has told of this one.
        expect(says('--- \ntags: [a]\n--- # b\n---\n')[1]).toMatch(/Source contains multiple documents/);
        expect(says('\ufeff---\ntags: [a]\n---\n')).toEqual(['1 [\ufeff---] The frontmatter follows a byte order mark']);
        // Nothing under a key left out reaches the calendar.
        expect(says('---\nevents:\n  ~:\n    start: soon\n  A: { start: soon }\n---\n')).toEqual([
            '3 [~] The listing leaves out a null key in `events`',
            '5 [soon] Invalid start "soon" of "A". Write it as 2026-12-24 or 2026-12-24 10',
        ]);
        expect(says('---\n1: a\n"1": b\n---\n')).toEqual(['2 [1] The listing keeps only the later of two frontmatter keys named `1` at the top level']);
        expect(says('---\ntags: [a]\n---\n\n...\n---  \n')).toEqual([]);
    });

    it('marks a control character, which moried reads no frontmatter with', () => {
        expect(marked('tags: [a\u0007]\nevents: 5')).toEqual([
            '2 ! [\u0007] Control characters are not allowed: this is U+0007, and moried reads no frontmatter that holds one',
        ]);
    });

    it('marks the first line of a task without frontmatter, and no other note\'s', () => {
        const said = 'Has no frontmatter, so no task: block. The task tree draws it as Backlog; list_tasks gives it no status.';
        const says = (text: string, at: { path: string } = task) => frontmatterProblems(text, at, present)
            .map(({ from, to, line, severity, message }) => `${line} ${severity} [${text.slice(from, to)}] ${message}`);
        expect(says('\n# Write  \n\nText\n')).toEqual([`2 warning [# Write] ${said}`]);
        // A rule drawn across the top.
        expect(says('---\n\nText\n')).toEqual([`1 warning [---] ${said}`]);
        expect(says('---\ntask:\n  status:\n')).toEqual(['1 error [---] The frontmatter has no --- line to end it, so nothing reads it.']);
        // Of one with nothing in it there is no place, and it may still be loading.
        expect(says('')).toEqual([]);
        expect(says('\n')).toEqual([]);
        expect(says('# Write\n', note)).toEqual([]);
        expect(says('# Write\n', { path: '.tasks/notes.md' })).toEqual([]);
    });

    it('marks tags where search leaves them out', () => {
        expect(marked('tags: [a]', { path: '.mory/a.md' })).toEqual(['2 ? [tags] Its tags are in the tag tree and moried\'s tools, but text and semantic search leave .mory/ out.']);
        expect(marked('tags: []', { path: '.mory/a.md' })).toEqual([]);
    });

    it('marks what the calendar says of a rule beside what the schema says, unless it is the same', () => {
        const rule = (...lines: string[]) => marked(event('repeat:', ...lines.map((line) => `  ${line}`))).map((line) => line.slice(0, 74));
        expect(rule('freq: daily', 'wkst: noday', 'until: 2020-01-01')).toEqual([
            '5 ! [repeat] The rule of "A": until "2020-01-01" is before start "2026-12-',
            '7 ! [noday] wkst: must be one of sun, mon, tue, wed, thu, fri, sat',
        ]);
        expect(rule('freq: daily', 'until: 2020-01-01', 'count: 3')).toEqual([
            '5 ! [repeat] repeat: must not have both until and count',
            '5 ! [repeat] The rule of "A": until "2020-01-01" is before start "2026-12-',
        ]);
        // One mistake, in the words of the schema alone.
        expect(rule('freq: daily', 'interval: 0')).toEqual(['7 ! [0] interval: must be >= 1']);
        expect(rule('freq: daily', 'until:')).toEqual(['7 ! [until] until: must be string']);
        expect(rule('freq: daily', 'until: 2027-01-01', 'count: 3')).toEqual(['5 ! [repeat] repeat: must not have both until and count']);
        expect(rule('freq: often', 'until: 2020-01-01')).toEqual(['6 ! [often] freq: must be one of daily, weekly, monthly, yearly']);
        expect(rule('until: 2020-01-01')).toEqual(["5 ! [repeat] repeat: must have required property 'freq'"]);
    });

    // As a list is typed, its next item is empty for a while.
    it('marks an empty item of a list at its dash', () => {
        expect(marked('created_at: 2026-10-04 14:05:12+09:00\ntags:\n  - a\n  -')).toEqual(['5 ! [-] tags: must be string']);
        expect(marked(event('times:', '  - start: 2026-12-24', '  -'))).toEqual(['7 ! [-] times: must be object']);
        expect(marked(event('repeat:', '  freq: weekly', '  byday:', '    - # Later', '    - wed'))).toEqual(['8 ! [-] byday: must be string']);
    });

    it('names the key a mistake is at, a number for a name included', () => {
        expect(marked('events:\n  2026:\n    color: red')).toEqual(['3 ! [2026] 2026: must have one of start, instances, times']);
        expect(marked(event('times: [5]'))).toEqual(['5 ! [5] times: must be object']);
    });

    it('marks the start a rule cannot be read from, not the rule', () => {
        expect(marked('events:\n  A:\n    start: tomorrow\n    end: +1h\n    repeat:\n      freq: daily')).toEqual([
            '4 ! [tomorrow] The rule of "A": Unusable start "tomorrow". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00',
        ]);
    });

    it('marks a value that is a mapping or an alias where the event holds it, and once', () => {
        expect(marked('events:\n  A:\n    start: { at: 5 }')).toEqual(['4 ! [start] start: must be string']);
        expect(marked(event('alarms: { at: -5m }'))).toEqual(['5 ! [alarms] alarms: must be string or array']);
        expect(marked('when: &when never\nevents:\n  A:\n    start: *when')).toEqual([
            '5 ! [*when] Invalid start "never" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00',
        ]);
    });

    it('marks each listed occurrence at fault, and not those beside it', () => {
        expect(marked('events:\n  A:\n    instances:\n      - start: 2026-12-24\n      - start: 2026/13/45\n      - start: 2026-12-26')).toEqual([
            '6 ! [2026/13/45] Invalid start "2026/13/45" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00',
        ]);
    });

    it('marks a task\'s dates and estimate no reader takes, and what the older model stored', () => {
        const of = (...lines: string[]) => marked(['task:', '  status:', '    kind: todo', ...lines.map((line) => `  ${line}`)].join('\n'), task);
        expect(of('due_by: soon')).toEqual(['5 ! [soon] due_by "soon" is not read.']);
        expect(of('deadline: 2026-12-24 10:00:00.5+09:00')).toEqual(['5 ! [2026-12-24 10:00:00.5+09:00] Invalid deadline "2026-12-24 10:00:00.5+09:00" of "this task". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00']);
        expect(of('available_from: soon')).toEqual(['5 ! [soon] available_from "soon" is not read.']);
        expect(of('estimate: 99999999999999999999h')).toEqual(['5 ! [99999999999999999999h] estimate "99999999999999999999h" is not read.']);
        // What the schema refuses of an alarm is said there alone, and what only its reader refuses too.
        expect(of('due_by: 2026-12-24', 'deadline: 2026-12-25', 'alarms:', '  due_by: [10m]', '  deadline: -400d')).toEqual([
            '8 ! [10m] due_by: is not in the form it should be, such as -10m or -1h: "10m"',
            '9 ! [-400d] Invalid alarms "-400d" of "this task"',
        ]);
        expect(of('progress: 30')).toEqual(['5 ? [progress] progress is what the older task model stored.']);
        expect(of('importance: 3')).toEqual(['5 ? [importance] importance as a number is what the older task model stored.']);
        expect(of('importance: urgent')).toEqual(['5 ! [urgent] importance: must be one of low, medium, high']);
    });

    // A task by its path, which no reader finds a status in.
    it('marks a note in the task tree that holds no task', () => {
        const said = 'Has no task: block. The task tree draws it as Backlog; list_tasks gives it no status.';
        expect(marked('tags: [a]', task)).toEqual([`1 ? [---] ${said}`]);
        expect(marked('', task)).toEqual([`1 ? [---] ${said}`]);
        expect(marked('tags: [a]\ntask:', task)).toEqual([`3 ? [task] ${said}`]);
        expect(marked('task: todo', task)).toEqual(['2 ! [todo] task: must be object']);
        expect(marked('tags: [a]', { path: '.tasks/notes.md' })).toEqual([]);
    });

    // Each met in real notes, where nothing said so.
    it('marks a key nothing reads, and the one it is nearly', () => {
        expect(marked(event('categori: meeting'))).toEqual(['5 ? [categori] categori is no key mory reads here. Did you mean category?']);
        expect(marked(event('desc: a'))).toEqual(['5 ? [desc] desc is no key mory reads here.']);
        expect(marked('events:\n  A:\n    times:\n      - start: 2026-12-24\n        skipped: true')).toEqual(['6 ? [skipped] skipped is no key mory reads here.']);
        // Of an override alone, whatever the schema refuses of it elsewhere.
        expect(marked('events:\n  A:\n    times:\n      - start: 2026-12-24\n        at: 2026-12-24')).toEqual(['6 ? [at] at is no key mory reads here.']);
        expect(marked(event('times: []', 'ical: { uid: a, calender: b }'))).toEqual(['6 ? [calender] calender is no key mory reads here. Did you mean calendar?']);
    });

    it('lets a note hold keys of its own at the top, short of one that is nearly mory\'s', () => {
        expect(marked('title: A\nauthor: me\naliases: [b]')).toEqual([]);
        expect(marked('Title: A')).toEqual([]);
        expect(marked('event: {}\ntag: [a]')).toEqual([
            '2 ? [event] event is no key mory reads here. Did you mean events?',
            '3 ? [tag] tag is no key mory reads here. Did you mean tags?',
        ]);
    });

    it('suggests only a key that would do there', () => {
        // Written by moried, which refuses a note that brings its own.
        expect(marked('created-at: 2026-12-24')).toEqual([]);
        // A block that makes no task of a note outside the task tree.
        expect(marked('tasks: [a]')).toEqual([]);
        expect(marked('tasks: [a]\ntask:\n  status:\n    kind: todo', task)).toEqual(['2 ? [tasks] tasks is no key mory reads here.']);
        // There already, or not to stand beside what is.
        expect(marked('tag: a\ntags: [b]')).toEqual(['2 ? [tag] tag is no key mory reads here.']);
        expect(marked(event('starts: 10:00'))).toEqual(['5 ? [starts] starts is no key mory reads here.']);
        // The older spelling of `instances`.
        expect(marked(event('time: 10:00'))).toEqual(['5 ? [time] time is no key mory reads here.']);
    });

    // Each mistake was looked for through the whole list, and met again at every occurrence, which took
    // 39 seconds of 3000, past what a test is given.
    it('marks the mistakes of a long list in time', () => {
        const times = Array.from({ length: 3000 }, () => ['  - start: 2026-12-24', '    end: 5', '    note: 5']).flat();
        const found = frontmatterProblems(`---\n${event('times:', ...times)}\n---\n`, note, present);
        expect(found).toHaveLength(6000);
        expect(found.at(-1)).toMatchObject({ line: 9005, message: 'note: must be string' });
    });

    it('looks again only at what bears on it', () => {
        const text = '---\ntags: 5\n---\n\n# A\n';
        const first = frontmatterProblems(text, note, present);
        expect(frontmatterProblems(`${text}More.`, note, { ...present, now: '2026-12-23 14:20:35' })).toBe(first);
        expect(frontmatterProblems(text.replace('5', '[a]'), note, present)).toEqual([]);
        expect(frontmatterProblems(text, note, present)).toEqual(first);
        // As the categories arrive, and as the day turns.
        const meeting = `---\n${event('category: meeting')}\n---\n`;
        expect(frontmatterProblems(meeting, note, present)).toEqual([]);
        expect(frontmatterProblems(meeting, { ...note, categories: new Map() }, present)).toHaveLength(1);
        const yearly = `---\n${event('repeat: { freq: yearly }', 'exclusions: [2028-06-01]')}\n---\n`;
        expect(frontmatterProblems(yearly, note, present)).not.toBe(frontmatterProblems(yearly, note, { ...present, today: '2027-12-23' }));
    });

    it('marks an alias inside what it names, whose value has no end', () => {
        const said = (name: string) => `${name} is inside what it names, so it has no end, and moried reads no frontmatter that holds one`;
        expect(marked('tags: &a [*a]')).toEqual([`2 ! [*a] ${said('*a')}`]);
        expect(marked('x: &x\n  y: &y { z: 1 }\n  a: [*y, *x]')).toEqual([`4 ! [*x] ${said('*x')}`]);
    });

    it('reads through an alias, and survives one that names nothing', () => {
        expect(marked('events:\n  A: &a\n    start: soon\n  B: *a')[0]).toBe('4 ! [soon] Invalid start "soon" of "A". Write it as 2026-12-24 or 2026-12-24 10:00:00+09:00');
        expect(marked('events: *none')).toEqual(['2 ! [*none] Unresolved alias (the anchor must be set before the alias): none']);
        expect(marked('tags: [a]\nevents:\n  A:\n    start: *late\nwhen: &late 2026-12-24')).toEqual([
            '5 ! [*late] Unresolved alias (the anchor must be set before the alias): late',
        ]);
    });
});
