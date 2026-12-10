import { describe, expect, it } from 'vitest';

import { linkedFile } from '@/note-links';

describe('linkedFile', () => {
    it('reads a link that starts with a slash from the repository root', () => {
        expect(linkedFile('/linux/d-bus.md', 'linux/notifications.md')).toEqual({ path: 'linux/d-bus.md', rest: '' });
        expect(linkedFile('/ideas.md', '.tasks/1/2.md')).toEqual({ path: 'ideas.md', rest: '' });
        expect(linkedFile('/ideas.md', undefined)).toEqual({ path: 'ideas.md', rest: '' });
    });

    it('reads any other path from the directory of the linking note', () => {
        expect(linkedFile('d-bus.md', 'linux/notifications.md')).toEqual({ path: 'linux/d-bus.md', rest: '' });
        expect(linkedFile('./d-bus.md', 'linux/notifications.md')).toEqual({ path: 'linux/d-bus.md', rest: '' });
        expect(linkedFile('../ideas.md', 'linux/notifications.md')).toEqual({ path: 'ideas.md', rest: '' });
        expect(linkedFile('ideas/draft.md', 'ideas.md')).toEqual({ path: 'ideas/draft.md', rest: '' });
    });

    it('needs the linking note to read a path from its directory', () => {
        expect(linkedFile('d-bus.md', undefined)).toBeNull();
    });

    it('keeps what follows the path as written', () => {
        expect(linkedFile('/docker.md#h-userns-remap', 'a.md')).toEqual({ path: 'docker.md', rest: '#h-userns-remap' });
        expect(linkedFile('b.md?mode=edit#h-x', 'a.md')).toEqual({ path: 'b.md', rest: '?mode=edit#h-x' });
    });

    it('decodes the path as the renderer encodes it', () => {
        // The Markdown renderer percent-encodes what a link destination holds beyond ASCII.
        expect(linkedFile('/%E6%97%A5%E8%A8%98.md', 'a.md')).toEqual({ path: '日記.md', rest: '' });
        // Raw HTML keeps the name as written.
        expect(linkedFile('/日記.md', 'a.md')).toEqual({ path: '日記.md', rest: '' });
        expect(linkedFile('/100%.md', 'a.md')).toEqual({ path: '100%.md', rest: '' });
    });

    it.each([
        'https://example.com/a.md',
        'mailto:someone@example.com',
        '//example.com/a.md',
        '#h-section',
        '?mode=edit',
        '',
        '/',
        '../../outside.md',
        // A scheme, to the browser as much as to this.
        'post-2022-09-05T11:56.png',
    ])('names no file of the repository by %s', (href) => {
        expect(linkedFile(href, 'linux/notifications.md')).toBeNull();
    });
});
