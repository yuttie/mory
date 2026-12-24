import { describe, expect, it } from 'vitest';

import { withoutCreationTime } from '@/note-copy';

describe('withoutCreationTime', () => {
    it.each([
        ['first', '---\ncreated_at: 2026-10-04 14:05:12+09:00\ntags: [work]\n---\n\n# A\n', '---\ntags: [work]\n---\n\n# A\n'],
        ['last', '---\ntags: [work]\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# A\n', '---\ntags: [work]\n---\n\n# A\n'],
        ['alone', '---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\n# A\n', '---\n---\n\n# A\n'],
        ['with nothing in it', '---\ncreated_at:\ntags: [work]\n---\n', '---\ntags: [work]\n---\n'],
        ['on a line of its own under its key', '---\ncreated_at:\n    2026-10-04 14:05:12+09:00\ntags: [work]\n---\n', '---\ntags: [work]\n---\n'],
        ['in quotes', '---\n"created_at": \'2026-10-04 14:05:12+09:00\'\ntags: [work]\n---\n', '---\ntags: [work]\n---\n'],
        ['with a comment', '---\ncreated_at: 2026-10-04 # a Sunday\ntags: [work]\n---\n', '---\ntags: [work]\n---\n'],
        ['between fences with blanks after them', '--- \ncreated_at: 2026-10-04\ntags: [work]\n---\t\n', '--- \ntags: [work]\n---\t\n'],
        ['after a byte-order mark', '\uFEFF---\ncreated_at: 2026-10-04\ntags: [work]\n---\n', '\uFEFF---\ntags: [work]\n---\n'],
        ['in a note of CRLF lines', '---\r\ncreated_at: 2026-10-04\r\ntags: [work]\r\n---\r\n\r\n# A\r\n', '---\r\ntags: [work]\r\n---\r\n\r\n# A\r\n'],
    ])('takes out a time that is %s', (_where, text, expected) => {
        expect(withoutCreationTime(text)).toBe(expected);
    });

    it('leaves the rest as it is written', () => {
        const rest = '# Kept\ntags:   [ work,home ]\n\n# When it is on\nevents:\n  Meeting: { start: 2026-10-04 10:00:00+09:00 }  # weekly\n';
        const body = '\n# A\n\n---\ncreated_at: 2020-01-01\n---\n';
        expect(withoutCreationTime(`---\n${rest}created_at: 2026-10-04\nnote: |\n  a\n---\n${body}`)).toBe(`---\n${rest}note: |\n  a\n---\n${body}`);
    });

    it.each([
        ['has no frontmatter', '# A\n\n---\ncreated_at: 2026-10-04\n---\n'],
        ['has no such key', '---\ntags: [work]\nevents:\n  created_at: { start: 2026-10-04 }\n---\n'],
        ['has frontmatter with nothing in it', '---\n---\n\n# A\n'],
        ['has frontmatter that is a list', '---\n- created_at: 2026-10-04\n---\n'],
        // Taken out by its line, either would lose or break what stands beside it.
        ['is written on one line', '---\n{ created_at: 2026-10-04, tags: [work] }\n---\n'],
        ['takes another value from it', '---\ncreated_at: &made 2026-10-04\nevents:\n  Made: { start: *made }\n---\n'],
        ['does not read', '---\ncreated_at: 2026-10-04\ntags: [\n---\n'],
        ['is not closed', '---\ncreated_at: 2026-10-04\n\n# A\n'],
    ])('leaves a text that %s', (_what, text) => {
        expect(withoutCreationTime(text)).toBe(text);
    });
});
