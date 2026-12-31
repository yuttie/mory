import { describe, expect, it } from 'vitest';

import { linkedFile, namedFile } from '@/note-links';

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

    it('reads a name that holds what ends a path only where it is encoded', () => {
        expect(linkedFile('/name%23draft%3F100%25.md', 'a.md')).toEqual({ path: 'name#draft?100%.md', rest: '' });
        expect(linkedFile('my%20photo.png#top', 'linux/notifications.md')).toEqual({ path: 'linux/my photo.png', rest: '#top' });
    });

    it('climbs by a dot segment however it is written, as the browser does', () => {
        expect(linkedFile('%2E%2E/ideas.md', 'linux/notifications.md')).toEqual({ path: 'ideas.md', rest: '' });
        expect(linkedFile('%2e%2e/%2e%2e/outside.md', 'linux/notifications.md')).toBeNull();
    });

    it('names a directory with or without the slash that ends it', () => {
        expect(linkedFile('/linux/', 'a.md')).toEqual({ path: 'linux', rest: '' });
        expect(linkedFile('./', 'linux/notifications.md')).toEqual({ path: 'linux', rest: '' });
        // The root itself is no file.
        expect(linkedFile('./', 'a.md')).toBeNull();
    });

    it('takes a backslash for part of a name', () => {
        // The browser reads one as a slash, so `/\example.com` left as written leads to another
        // site: as a name it stays in the repository.
        expect(linkedFile('/\\example.com', 'a.md')).toEqual({ path: '\\example.com', rest: '' });
        expect(linkedFile('img\\desk.png', 'linux/notifications.md')).toEqual({ path: 'linux/img\\desk.png', rest: '' });
    });

    it.each([
        'https://example.com/a.md',
        'HTTPS://EXAMPLE.COM/a.md',
        'mailto:someone@example.com',
        'javascript:alert(1)',
        'data:image/png;base64,AAAA',
        '//example.com/a.md',
        '#h-section',
        '?mode=edit',
        '',
        '/',
        '../../outside.md',
        '/../outside.md',
        // A scheme, to the browser as much as to this.
        'plot-2024-01-01T09:30.png',
    ])('names no file of the repository by %s', (href) => {
        expect(linkedFile(href, 'linux/notifications.md')).toBeNull();
    });
});

describe('namedFile', () => {
    it('finds a file as a link does, by the name it has', () => {
        expect(namedFile('photos/pen.png', 'log/item.md')).toBe('log/photos/pen.png');
        expect(namedFile('../pen.png', 'log/item.md')).toBe('pen.png');
        expect(namedFile('/50%20off #1?.png', 'log/item.md')).toBe('50%20off #1?.png');
        expect(namedFile('shot-2026-01-01T09:30.png', 'log/item.md')).toBe('log/shot-2026-01-01T09:30.png');
        expect(namedFile('../../pen.png', 'log/item.md')).toBeNull();
    });
});
