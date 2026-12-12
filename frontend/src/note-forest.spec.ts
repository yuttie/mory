import { describe, expect, it, vi } from 'vitest';

import type { ListEntry2 } from '@/api';
import { toNestedForest } from '@/forest';
import {
    buildNoteForest,
    canHaveChildNote,
    childNotePath,
    compareByLatestDesc,
    isDirectory,
    isHiddenPath,
    noteBreadcrumbs,
    noteMoves,
    noteRouteFor,
    parentNoteOf,
} from '@/note-forest';
import type { NoteNode, NoteTreeItem } from '@/note-forest';

function entry(path: string, options: Partial<ListEntry2> = {}): ListEntry2 {
    return {
        path,
        size: 1,
        mime_type: 'text/markdown',
        metadata: { tags: [] },
        title: null,
        time: '2024-05-01T12:00:00+00:00',
        ...options,
    };
}

const at = (day: number) => `2024-05-${String(day).padStart(2, '0')}T12:00:00+00:00`;

describe('note breadcrumbs', () => {
    it('uses note titles and the directory-cover rule for ancestors', () => {
        expect(noteBreadcrumbs([
            entry('projects.md', { title: 'Projects' }),
            entry('projects/team.markdown', { title: 'Our team' }),
        ], 'projects/team/drafts/new.md', 'New idea')).toEqual([
            { title: 'Projects', to: { name: 'Note', params: { path: ['projects.md'] } } },
            { title: 'Our team', to: { name: 'Note', params: { path: ['projects', 'team.markdown'] } } },
            { title: 'drafts' },
            { title: 'New idea' },
        ]);
    });

    it('does not link a directory to a non-Markdown file', () => {
        expect(noteBreadcrumbs([
            entry('photo.jpg', { mime_type: 'image/jpeg', title: 'Photo' }),
        ], 'photo/note.md', 'Note')).toEqual([{ title: 'photo' }, { title: 'Note' }]);
    });

    it('keeps reserved characters in route segments and falls back to a parent filename', () => {
        expect(noteBreadcrumbs([
            entry('Q&A #1.md'),
        ], 'Q&A #1/new.md', 'New')).toEqual([
            { title: 'Q&A #1.md', to: { name: 'Note', params: { path: ['Q&A #1.md'] } } },
            { title: 'New' },
        ]);
    });

    it('shows ancestors for unsaved and hidden notes, and a lone title at the root', () => {
        expect(noteBreadcrumbs([], '.events/new.md', 'Meeting')).toEqual([
            { title: '.events' },
            { title: 'Meeting' },
        ]);
        expect(noteBreadcrumbs([], 'new.md', 'New note')).toEqual([{ title: 'New note' }]);
    });
});

interface Shape { id: string; children?: Shape[] }

function shapeOf(entries: ListEntry2[], prefix = ''): Shape[] {
    const forest = buildNoteForest(entries, prefix);
    return toNestedForest<NoteNode, Shape>(forest, forest.roots, (node, kids) =>
        ({ id: node.id, ...(kids !== undefined ? { children: kids } : {}) }));
}

describe('hidden paths', () => {
    it('recognise the application\'s own directories', () => {
        expect(isHiddenPath('.tasks/a.md')).toBe(true);
        expect(isHiddenPath('.mory/config.yaml')).toBe(true);
        expect(isHiddenPath('notes/.hidden/a.md')).toBe(true);
        expect(isHiddenPath('notes/a.md')).toBe(false);
    });

    // Filtered before the build rather than rejected by the policy, which would put a line in the
    // console on every recompute for the couple of hundred entries stored under `.tasks/`.
    it('are dropped without a warning', () => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
        expect(shapeOf([entry('.tasks/a.md'), entry('.mory/b.yaml'), entry('note.md')]))
            .toEqual([{ id: 'note.md' }]);
        expect(warn).not.toHaveBeenCalled();
        warn.mockRestore();
    });
});

describe('the directory-cover rule', () => {
    it('synthesizes a directory when no file covers it', () => {
        const forest = buildNoteForest([entry('proj/x.md')]);
        expect(shapeOf([entry('proj/x.md')]))
            .toEqual([{ id: 'proj', children: [{ id: 'proj/x.md' }] }]);
        expect(isDirectory(forest.byId.get('proj') as NoteNode)).toBe(true);
        expect(isDirectory(forest.byId.get('proj/x.md') as NoteNode)).toBe(false);
    });

    it('nests under the note that covers the directory instead', () => {
        expect(shapeOf([entry('proj.md'), entry('proj/x.md')]))
            .toEqual([{ id: 'proj.md', children: [{ id: 'proj/x.md' }] }]);
    });

    // Both parenting styles in one tree, which is the point of the shared rule.
    it('mixes a covered and an uncovered directory without a second code path', () => {
        expect(shapeOf([entry('a.md'), entry('a/x.md'), entry('b/y.md')])).toEqual([
            { id: 'a.md', children: [{ id: 'a/x.md' }] },
            { id: 'b', children: [{ id: 'b/y.md' }] },
        ]);
    });

    it('does not let a non-note swallow a directory of the same name', () => {
        expect(shapeOf([
            entry('photo.jpg', { mime_type: 'image/jpeg' }),
            entry('photo/x.md'),
        ])).toEqual([
            { id: 'photo', children: [{ id: 'photo/x.md' }] },
            { id: 'photo.jpg' },
        ]);
    });

    it('roots a subtree read under a deeper prefix', () => {
        expect(shapeOf([entry('proj/deep/x.md')], 'proj/'))
            .toEqual([{ id: 'proj/deep', children: [{ id: 'proj/deep/x.md' }] }]);
    });
});

describe('latest', () => {
    it('gives a synthesized directory the newest time beneath it', () => {
        const forest = buildNoteForest([
            entry('proj/old.md', { time: at(1) }),
            entry('proj/new.md', { time: at(9) }),
        ]);
        expect(forest.byId.get('proj')?.mtime).toBe('');
        expect(forest.byId.get('proj')?.latest).toBe(at(9));
    });

    it('gives a covering note the newest time beneath it, keeping its own mtime', () => {
        const forest = buildNoteForest([
            entry('proj.md', { time: at(1) }),
            entry('proj/child.md', { time: at(9) }),
        ]);
        expect(forest.byId.get('proj.md')?.mtime).toBe(at(1));
        expect(forest.byId.get('proj.md')?.latest).toBe(at(9));
    });

    it('carries the newest time up through several levels', () => {
        const forest = buildNoteForest([
            entry('a/b/c/deep.md', { time: at(9) }),
            entry('a/shallow.md', { time: at(2) }),
        ]);
        expect(forest.byId.get('a')?.latest).toBe(at(9));
        expect(forest.byId.get('a/b')?.latest).toBe(at(9));
        expect(forest.byId.get('a/b/c')?.latest).toBe(at(9));
    });

    it('leaves a leaf with its own time', () => {
        const forest = buildNoteForest([entry('note.md', { time: at(3) })]);
        expect(forest.byId.get('note.md')?.latest).toBe(at(3));
    });
});

describe('ordering', () => {
    it('interleaves directories and files by recency', () => {
        expect(shapeOf([
            entry('old-note.md', { time: at(1) }),
            entry('mid/x.md', { time: at(5) }),
            entry('new-note.md', { time: at(9) }),
            entry('oldest/y.md', { time: at(2) }),
        ]).map((n) => n.id)).toEqual(['new-note.md', 'mid', 'oldest', 'old-note.md']);
    });

    it('lifts a directory to the top when a file deep inside it is touched', () => {
        const before = shapeOf([
            entry('recent.md', { time: at(5) }),
            entry('archive/deep/x.md', { time: at(1) }),
        ]).map((n) => n.id);
        const after = shapeOf([
            entry('recent.md', { time: at(5) }),
            entry('archive/deep/x.md', { time: at(9) }),
        ]).map((n) => n.id);
        expect(before).toEqual(['recent.md', 'archive']);
        expect(after).toEqual(['archive', 'recent.md']);
    });

    it('orders by the instant, not by the string, across time zones', () => {
        // 09:00+09:00 is 00:00Z, an hour before 01:00Z, though it sorts after as text.
        expect(shapeOf([
            entry('east.md', { time: '2024-05-01T09:00:00+09:00' }),
            entry('utc.md', { time: '2024-05-01T01:00:00+00:00' }),
        ]).map((n) => n.id)).toEqual(['utc.md', 'east.md']);
    });

    it('breaks a tie on the path, so the order is stable', () => {
        const a = entry('zzz.md', { time: at(3) });
        const b = entry('aaa.md', { time: at(3) });
        expect(shapeOf([a, b]).map((n) => n.id)).toEqual(shapeOf([b, a]).map((n) => n.id));
        expect(shapeOf([a, b]).map((n) => n.id)).toEqual(['aaa.md', 'zzz.md']);
    });

    it('sorts nested siblings by recency too', () => {
        expect(shapeOf([
            entry('proj/old.md', { time: at(1) }),
            entry('proj/new.md', { time: at(9) }),
        ])).toEqual([{ id: 'proj', children: [{ id: 'proj/new.md' }, { id: 'proj/old.md' }] }]);
    });

    it('puts a node with no parsable time last', () => {
        const node = (id: string, latest: string) => ({ id, latest }) as NoteNode;
        expect(compareByLatestDesc(node('a', ''), node('b', at(1)))).toBeGreaterThan(0);
        expect(compareByLatestDesc(node('a', at(1)), node('b', ''))).toBeLessThan(0);
    });
});

describe('the row', () => {
    it('shows the entry title when there is one', () => {
        const forest = buildNoteForest([entry('proj/note.md', { title: 'A Real Title' })]);
        expect(forest.byId.get('proj/note.md')?.title).toBe('A Real Title');
        expect(forest.byId.get('proj/note.md')?.name).toBe('note.md');
    });

    it('falls back to the filename when the entry has no title', () => {
        const forest = buildNoteForest([entry('proj/untitled.md')]);
        expect(forest.byId.get('proj/untitled.md')?.title).toBe('untitled.md');
    });

    it('shows a directory by its own name, not its whole path', () => {
        const forest = buildNoteForest([entry('a/b/x.md')]);
        expect(forest.byId.get('a/b')?.title).toBe('b');
        expect(forest.byId.get('a/b')?.path).toBe('a/b');
    });
});

describe('noteRouteFor', () => {
    const routeOf = (path: string, mime: string) => {
        const forest = buildNoteForest([entry(path, { mime_type: mime })]);
        return noteRouteFor(forest.byId.get(path) as NoteNode);
    };

    it('sends media to the viewer and everything else to the editor', () => {
        expect(routeOf('a.png', 'image/png')).toEqual({ name: 'Media', params: { path: ['a.png'] } });
        expect(routeOf('a.mp4', 'video/mp4')).toEqual({ name: 'Media', params: { path: ['a.mp4'] } });
        expect(routeOf('a.pdf', 'application/pdf')).toEqual({ name: 'Media', params: { path: ['a.pdf'] } });
        expect(routeOf('a.md', 'text/markdown')).toEqual({ name: 'Note', params: { path: ['a.md'] } });
        expect(routeOf('a.txt', 'text/plain')).toEqual({ name: 'Note', params: { path: ['a.txt'] } });
        expect(routeOf('a.bin', 'application/octet-stream')).toEqual({ name: 'Note', params: { path: ['a.bin'] } });
    });

    it('keeps the whole path, not just the name', () => {
        expect(routeOf('deep/nested/a.md', 'text/markdown')).toEqual({
            name: 'Note',
            params: { path: ['deep', 'nested', 'a.md'] },
        });
    });

    it('has nowhere to send a directory', () => {
        const forest = buildNoteForest([entry('proj/x.md')]);
        expect(noteRouteFor(forest.byId.get('proj') as NoteNode)).toBeNull();
    });
});

describe('the nested shape', () => {
    it('omits children on a leaf, so the tree can tell a folder from a file', () => {
        const forest = buildNoteForest([entry('a.md')]);
        const [leaf] = toNestedForest<NoteNode, NoteTreeItem>(forest, forest.roots, (node, kids) =>
            ({ ...node, ...(kids !== undefined ? { children: kids } : {}) }));
        expect('children' in leaf).toBe(false);
    });
});

describe('childNotePath', () => {
    it('names a file in the directory the parent covers', () => {
        expect(childNotePath('foo/bar.md', 'x')).toBe('foo/bar/x.md');
        expect(childNotePath('top.md', 'x')).toBe('top/x.md');
        expect(childNotePath('foo/bar.markdown', 'x')).toBe('foo/bar/x.md');
    });

    it('is nested under the parent by the note tree', () => {
        const child = childNotePath('foo/bar.md', 'x');
        expect(shapeOf([entry('foo/bar.md'), entry(child)])).toEqual([
            { id: 'foo', children: [{ id: 'foo/bar.md', children: [{ id: child }] }] },
        ]);
    });
});

describe('canHaveChildNote', () => {
    it('accepts a Markdown file, wherever it is', () => {
        expect(canHaveChildNote('top.md')).toBe(true);
        expect(canHaveChildNote('foo/bar.md')).toBe(true);
        expect(canHaveChildNote('foo/bar.MARKDOWN')).toBe(true);
    });

    it('refuses what the note tree would not nest a child under', () => {
        // Only a Markdown file covers a directory, so these would get a synthesized sibling.
        expect(canHaveChildNote('notes/todo.txt')).toBe(false);
        expect(canHaveChildNote('notes/foo.mkd')).toBe(false);
        expect(canHaveChildNote('proj/readme')).toBe(false);
        // The tree leaves out the application's own directories.
        expect(canHaveChildNote('.tasks/a.md')).toBe(false);
        expect(canHaveChildNote('.events/a.md')).toBe(false);
        expect(canHaveChildNote('notes/.hidden/a.md')).toBe(false);
        // A path with an empty segment names no file.
        expect(canHaveChildNote('')).toBe(false);
        expect(canHaveChildNote('/a.md')).toBe(false);
        expect(canHaveChildNote('a//b.md')).toBe(false);
    });

    it('agrees with the tree: a child of every accepted path nests under it', () => {
        for (const parent of ['top.md', 'foo/bar.md', 'foo/bar.markdown', 'a/b/c.md']) {
            expect(canHaveChildNote(parent)).toBe(true);
            const child = childNotePath(parent, 'x');
            const forest = buildNoteForest([entry(parent), entry(child)]);
            expect(forest.byId.get(child)?.parent).toBe(parent);
        }
    });

    it('agrees with the tree: a child of a refused file is not nested under it', () => {
        const parent = 'notes/todo.txt';
        const child = childNotePath(parent, 'x');
        const forest = buildNoteForest([entry(parent, { mime_type: 'text/plain' }), entry(child)]);
        expect(forest.byId.get(child)?.parent).not.toBe(parent);
    });
});

describe('the note above a note', () => {
    const entries = [
        entry('projects.md'),
        entry('projects/plan.md'),
        entry('loose/draft.md'),
        entry('photo.jpg', { mime_type: 'image/jpeg' }),
        entry('photo/caption.md'),
    ];

    it('is the note covering its directory', () => {
        expect(parentNoteOf(entries, 'projects/plan.md')).toBe('projects.md');
    });

    it('is none at the top level, or in a directory no note covers', () => {
        expect(parentNoteOf(entries, 'projects.md')).toBeNull();
        expect(parentNoteOf(entries, 'loose/draft.md')).toBeNull();
        expect(parentNoteOf(entries, 'photo/caption.md')).toBeNull();
    });
});

describe('moving a note', () => {
    const entries = [
        entry('projects.md'),
        entry('projects/plan.md'),
        entry('projects/plan/step.md'),
        entry('projects/plan/step/detail.md'),
        entry('projects/plan/figure.png', { mime_type: 'image/png' }),
        entry('projects/planning.md'),
        entry('ideas.md'),
        entry('archive.md'),
        entry('archive/ideas.md'),
        entry('stray/note.md'),
    ];

    it('takes everything under the note along, the note first', () => {
        expect(noteMoves(entries, 'projects/plan.md', 'ideas.md')).toEqual({
            moves: [
                ['projects/plan.md', 'ideas/plan.md'],
                ['projects/plan/step.md', 'ideas/plan/step.md'],
                ['projects/plan/step/detail.md', 'ideas/plan/step/detail.md'],
                ['projects/plan/figure.png', 'ideas/plan/figure.png'],
            ],
        });
    });

    it('moves a note to the top level', () => {
        expect(noteMoves(entries, 'projects/plan/step.md', null)).toEqual({
            moves: [
                ['projects/plan/step.md', 'step.md'],
                ['projects/plan/step/detail.md', 'step/detail.md'],
            ],
        });
    });

    it('leaves a note with a like name where it is', () => {
        expect(noteMoves(entries, 'projects/plan.md', null)).toEqual({
            moves: [
                ['projects/plan.md', 'plan.md'],
                ['projects/plan/step.md', 'plan/step.md'],
                ['projects/plan/step/detail.md', 'plan/step/detail.md'],
                ['projects/plan/figure.png', 'plan/figure.png'],
            ],
        });
    });

    it('changes nothing for a note already there', () => {
        expect(noteMoves(entries, 'projects/plan.md', 'projects.md')).toEqual({ moves: [] });
        expect(noteMoves(entries, 'ideas.md', null)).toEqual({ moves: [] });
    });

    it('refuses a move under the note itself', () => {
        expect(noteMoves(entries, 'projects/plan.md', 'projects/plan.md')).toHaveProperty('refusal');
        expect(noteMoves(entries, 'projects/plan.md', 'projects/plan/step/detail.md')).toHaveProperty('refusal');
    });

    it('refuses a path already taken', () => {
        expect(noteMoves(entries, 'ideas.md', 'archive.md')).toEqual({
            refusal: 'There is already a file at archive/ideas.md.',
        });
    });

    it("refuses a directory already where the note's own would go", () => {
        expect(noteMoves([...entries, entry('deep/stray.md')], 'deep/stray.md', null)).toEqual({
            refusal: 'There is already a directory at stray.',
        });
    });

    // A Git tree cannot hold a file and a directory of one name, and moried refuses such a rename
    // only when it comes to it, with the files before it moved already.
    it('refuses a file where a directory the move needs would go', () => {
        const blob = { mime_type: 'application/octet-stream' };
        expect(noteMoves([...entries, entry('ideas/plan', blob)], 'projects/plan.md', 'ideas.md')).toEqual({
            refusal: 'There is already a file at ideas/plan, where ideas/plan/step.md needs a directory.',
        });
        expect(noteMoves([...entries, entry('ideas', blob)], 'archive/ideas.md', 'ideas.md')).toEqual({
            refusal: 'There is already a file at ideas, where ideas/ideas.md needs a directory.',
        });
    });

    it('refuses a directory where a file the move brings would go', () => {
        expect(noteMoves([...entries, entry('ideas/plan/figure.png/x.md')], 'projects/plan.md', 'ideas.md')).toEqual({
            refusal: 'There is already a directory at ideas/plan/figure.png.',
        });
    });

    // Two notes covering one directory, as `a.md` and `a.markdown` do, have its files drawn under
    // the one listed first.
    it('takes along only the notes the tree draws under it', () => {
        const twins = [entry('a.markdown'), entry('a.md'), entry('a/c.md'), entry('p.md')];
        expect(noteMoves(twins, 'a.md', 'p.md')).toEqual({ moves: [['a.md', 'p/a.md']] });
        expect(noteMoves(twins, 'a.markdown', 'p.md')).toEqual({
            moves: [
                ['a.markdown', 'p/a.markdown'],
                ['a/c.md', 'p/a/c.md'],
            ],
        });
    });

    it('refuses to bring notes where another note would have them', () => {
        expect(noteMoves([entry('a.markdown'), entry('x/a.md'), entry('x/a/c.md')], 'x/a.md', null)).toEqual({
            refusal: 'a.markdown already has a for its notes.',
        });
        expect(noteMoves([entry('a.markdown'), entry('x/a.md')], 'x/a.md', null)).toEqual({
            moves: [['x/a.md', 'a.md']],
        });
    });

    it('moves a note up out of a directory holding nothing but itself', () => {
        const nested = [entry('t/t.md'), entry('t/t/step.md')];
        expect(noteMoves(nested, 't/t.md', null)).toEqual({
            moves: [
                ['t/t.md', 't.md'],
                ['t/t/step.md', 't/step.md'],
            ],
        });
        expect(noteMoves([...nested, entry('t/other.md')], 't/t.md', null)).toEqual({
            refusal: 'There is already a directory at t.',
        });
    });

    it('moves under a note that has no directory yet', () => {
        expect(noteMoves(entries, 'archive/ideas.md', 'stray/note.md')).toEqual({
            moves: [['archive/ideas.md', 'stray/note/ideas.md']],
        });
    });

    it('refuses a parent that can have no note under it', () => {
        expect(noteMoves(entries, 'ideas.md', '.mory/tasks.yaml')).toHaveProperty('refusal');
        expect(noteMoves(entries, 'ideas.md', 'projects/plan/figure.png')).toHaveProperty('refusal');
    });

    // As a note is until the listing is synced after its first save.
    it('takes along the notes under a note not listed yet', () => {
        const unlisted = entries.filter((entry) => entry.path !== 'projects/plan.md');
        expect(noteMoves(unlisted, 'projects/plan.md', 'ideas.md')).toEqual(noteMoves(entries, 'projects/plan.md', 'ideas.md'));
        expect(noteMoves(unlisted, 'projects/plan.txt', 'ideas.md')).toEqual({
            moves: [['projects/plan.txt', 'ideas/plan.txt']],
        });
    });

    it('moves a file that covers nothing alone', () => {
        const withImage = [...entries, entry('ideas/plan.png', { mime_type: 'image/png' }), entry('ideas/plan/x.md')];
        expect(noteMoves(withImage, 'ideas/plan.png', 'archive.md')).toEqual({
            moves: [['ideas/plan.png', 'archive/plan.png']],
        });
    });
});
