import { describe, expect, it } from 'vitest';
import YAML from 'yaml';

import { readSavedSearches, savedSearchForest, savedSearchLeavesOut, writeSavedSearches } from '@/saved-searches';
import type { TaskTreeItem } from '@/task-forest';

describe('readSavedSearches', () => {
    it('reads each search with its name and query, in order', () => {
        expect(readSavedSearches({
            default_lead_time: '7d',
            saved_searches: [
                { name: 'Projects', query: '#project' },
                { name: '研究の論文', query: '論文 #研究' },
            ],
        })).toEqual({
            searches: [
                { name: 'Projects', query: '#project' },
                { name: '研究の論文', query: '論文 #研究' },
            ],
            problems: [],
        });
    });

    it('saves none, and says nothing, without a list', () => {
        expect(readSavedSearches({})).toEqual({ searches: [], problems: [] });
        expect(readSavedSearches({ saved_searches: null })).toEqual({ searches: [], problems: [] });
        expect(readSavedSearches(null)).toEqual({ searches: [], problems: [] });
        // Said once, by readTaskSettings.
        expect(readSavedSearches({ tasks: [], saved_searches: 'x' })).toEqual({ searches: [], problems: [] });
    });

    it('reports a block that is not a list', () => {
        expect(readSavedSearches({ saved_searches: { name: 'Projects', query: '#project' } })).toEqual({
            searches: [],
            problems: ['saved_searches must be a list.'],
        });
    });

    it('leaves out and reports a search it cannot list, and lists the rest', () => {
        expect(readSavedSearches({
            saved_searches: [
                '#project',
                { query: '#project' },
                { name: 2026, query: '#2026' },
                { name: ' ', query: '#trip' },
                { name: 'Blank', query: ' ' },
                { name: 'Hash alone', query: '#' },
                { name: 'Number', query: 3 },
                { name: 'Projects', query: '#project', color: 'red' },
                { name: 'Projects', query: '#area' },
                { name: 'Trips', query: '#trip' },
            ],
        })).toEqual({
            searches: [
                { name: 'Projects', query: '#project' },
                { name: 'Trips', query: '#trip' },
            ],
            problems: [
                'Saved search 1 must be a mapping with a name and a query.',
                'Saved search 2 has no name; give it one.',
                'Saved search 3 has a name that is not text; quote it.',
                'Saved search 4 has no name; give it one.',
                'Saved search "Blank" has no query; give it words or #tags.',
                'Saved search "Hash alone" has no query; give it words or #tags.',
                'Saved search "Number" has a query that is not text; quote it.',
                'Saved search "Projects" has color, which nothing reads.',
                'Saved search "Projects" is named twice; only the first is listed.',
            ],
        });
    });
});

describe('writeSavedSearches', () => {
    const projects = { name: 'Projects', query: '#project' };

    it('adds a block after the other settings, leaving them as written', () => {
        const source = '# Task settings\ndefault_lead_time: 7d # a week\nlead_time_by_tag:\n  paper: 30d\n';
        expect(writeSavedSearches(source, { kind: 'add', search: projects })).toBe(
            '# Task settings\ndefault_lead_time: 7d # a week\nlead_time_by_tag:\n  paper: 30d\n'
            + 'saved_searches:\n  - name: Projects\n    query: "#project"\n',
        );
    });

    it('adds a block to a file that is missing or empty', () => {
        expect(YAML.parse(writeSavedSearches('', { kind: 'add', search: projects }))).toEqual({ saved_searches: [projects] });
        expect(YAML.parse(writeSavedSearches('# nothing yet\n', { kind: 'add', search: projects }))).toEqual({ saved_searches: [projects] });
    });

    it('adds a search after the last, as the others are indented, keeping their comments', () => {
        const source = 'saved_searches:\n- name: Areas   # what never ends\n  query: "#area"\n\n# after\n';
        expect(writeSavedSearches(source, { kind: 'add', search: { name: '学生:山仲', query: '#学生:山仲' } })).toBe(
            'saved_searches:\n- name: Areas   # what never ends\n  query: "#area"\n- name: 学生:山仲\n  query: "#学生:山仲"\n\n# after\n',
        );
    });

    it('adds a search to a list that ends the file without a line break', () => {
        const source = 'saved_searches:\n    -   name: Areas\n        query: "#area"';
        const written = writeSavedSearches(source, { kind: 'add', search: projects });
        expect(written).toBe('saved_searches:\n    -   name: Areas\n        query: "#area"\n    -   name: Projects\n        query: "#project"');
        expect(YAML.parse(written).saved_searches).toEqual([{ name: 'Areas', query: '#area' }, projects]);
    });

    it('changes a search where it is, keeping the comments and keys beside it', () => {
        const source = 'saved_searches:\n  - name: Projects # now\n    query: \'#project\'\n    note: kept\n  - name: Areas\n    query: "#area"\n';
        expect(writeSavedSearches(source, { kind: 'update', name: 'Projects', search: { name: 'Now', query: '#project #focus' } })).toBe(
            'saved_searches:\n  - name: Now # now\n    query: "#project #focus"\n    note: kept\n  - name: Areas\n    query: "#area"\n',
        );
        // A query alone, the name left as written.
        expect(writeSavedSearches(source, { kind: 'update', name: 'Areas', search: { name: 'Areas', query: '#area -x' } })).toBe(
            'saved_searches:\n  - name: Projects # now\n    query: \'#project\'\n    note: kept\n  - name: Areas\n    query: "#area -x"\n',
        );
    });

    it('removes a search with its lines, and the block with the last', () => {
        const source = 'default_lead_time: 7d\nsaved_searches:\n  - name: Projects\n    query: "#project"\n  - name: Areas\n    query: "#area"\nwork_hours: 09:00-18:00\n';
        const removed = writeSavedSearches(source, { kind: 'remove', name: 'Projects' });
        expect(removed).toBe('default_lead_time: 7d\nsaved_searches:\n  - name: Areas\n    query: "#area"\nwork_hours: 09:00-18:00\n');
        expect(writeSavedSearches(removed, { kind: 'remove', name: 'Areas' })).toBe('default_lead_time: 7d\nwork_hours: 09:00-18:00\n');
    });

    it('writes afresh a list it cannot edit in place, meaning the same', () => {
        const source = 'saved_searches: [{name: Areas, query: "#area"}]\n';
        expect(YAML.parse(writeSavedSearches(source, { kind: 'add', search: projects }))).toEqual({
            saved_searches: [{ name: 'Areas', query: '#area' }, projects],
        });
        expect(YAML.parse(writeSavedSearches(source, { kind: 'update', name: 'Areas', search: { name: 'All areas', query: '#area' } }))).toEqual({
            saved_searches: [{ name: 'All areas', query: '#area' }],
        });
    });

    it('changes and removes the search listed under a name, not an item before it left out', () => {
        const source = 'saved_searches:\n  - name: Projects\n  - name: Projects\n    query: "#project"\n';
        expect(readSavedSearches(YAML.parse(source)).searches).toEqual([projects]);
        expect(writeSavedSearches(source, { kind: 'update', name: 'Projects', search: { name: 'Projects', query: '#area' } })).toBe(
            'saved_searches:\n  - name: Projects\n  - name: Projects\n    query: "#area"\n',
        );
        expect(writeSavedSearches(source, { kind: 'remove', name: 'Projects' })).toBe('saved_searches:\n  - name: Projects\n');
    });

    it('keeps what it does not read in the list as written', () => {
        const source = 'saved_searches:\n  - "#loose"\n  - name: Projects\n    query: "#project"\n';
        expect(writeSavedSearches(source, { kind: 'remove', name: 'Projects' })).toBe('saved_searches:\n  - "#loose"\n');
    });

    it('keeps a byte-order mark', () => {
        expect(writeSavedSearches('﻿default_lead_time: 7d\n', { kind: 'add', search: projects }).startsWith('﻿default_lead_time: 7d\nsaved_searches:\n')).toBe(true);
    });

    it('refuses a name another search has, a search gone, and one with nothing to search for', () => {
        const source = 'saved_searches:\n  - name: Projects\n    query: "#project"\n  - name: Areas\n    query: "#area"\n';
        expect(() => writeSavedSearches(source, { kind: 'add', search: { name: 'Areas', query: '#x' } })).toThrow('A search is saved as "Areas" already.');
        expect(() => writeSavedSearches(source, { kind: 'update', name: 'Projects', search: { name: 'Areas', query: '#x' } })).toThrow('A search is saved as "Areas" already.');
        expect(() => writeSavedSearches(source, { kind: 'remove', name: 'Trips' })).toThrow('No search is saved as "Trips" any more.');
        expect(() => writeSavedSearches(source, { kind: 'add', search: { name: ' ', query: '#x' } })).toThrow('A saved search needs a name.');
        expect(() => writeSavedSearches(source, { kind: 'add', search: { name: 'Hash', query: '# ' } })).toThrow('A saved search needs words or #tags');
    });

    it('refuses a file it cannot edit', () => {
        expect(() => writeSavedSearches('saved_searches: [', { kind: 'add', search: projects })).toThrow('It is not valid YAML');
        expect(() => writeSavedSearches('{default_lead_time: 7d}', { kind: 'add', search: projects })).toThrow('It must be a block mapping.');
        expect(() => writeSavedSearches('tasks: []\n', { kind: 'add', search: projects })).toThrow('legacy task data');
        expect(() => writeSavedSearches('saved_searches: x\n', { kind: 'add', search: projects })).toThrow('is not a list');
    });
});

function task(title: string, { tags, status = 'todo', children }: { tags?: string[]; status?: string; children?: TaskTreeItem[] } = {}): TaskTreeItem {
    return {
        id: title,
        parent: null,
        uuid: title,
        name: null,
        path: `.tasks/${title}.md`,
        size: 0,
        mime_type: 'text/markdown',
        metadata: { ...(tags === undefined ? {} : { tags }), task: { status: { kind: status } } } as TaskTreeItem['metadata'],
        title,
        mtime: '',
        ...(children === undefined ? {} : { children }),
    };
}

// The forest as titles, children nested under their parent's.
function titles(items: TaskTreeItem[]): unknown[] {
    return items.map((item) => item.children === undefined ? item.title : [item.title, titles(item.children)]);
}

describe('savedSearchForest', () => {
    const tree = [
        task('My research', {
            tags: ['area'],
            children: [
                task('Progress estimation', {
                    tags: ['area'],
                    children: [task('Experiment'), task('Paper', { tags: ['project'] })],
                }),
                task('Explain the research'),
            ],
        }),
        task('Student research', {
            tags: ['area'],
            children: [task('Conference talk', { tags: ['project'], children: [task('Book the hotel'), task('Slides', { status: 'done' })] })],
        }),
        task('Old project', { tags: ['project'], status: 'done' }),
    ];

    it('lists each task found with what is under it, in the order of the tree', () => {
        expect(titles(savedSearchForest(tree, '#project', []))).toEqual([
            'Paper',
            ['Conference talk', ['Book the hotel', 'Slides']],
            'Old project',
        ]);
    });

    it('lists a task found under another beside it, and leaves it out from under it', () => {
        expect(titles(savedSearchForest(tree, '#area', []))).toEqual([
            ['My research', ['Explain the research']],
            ['Progress estimation', ['Experiment', 'Paper']],
            ['Student research', [['Conference talk', ['Book the hotel', 'Slides']]]],
        ]);
    });

    it('leaves out the statuses hidden, among the tasks found and under them', () => {
        expect(titles(savedSearchForest(tree, '#project', ['done', 'canceled']))).toEqual([
            'Paper',
            ['Conference talk', ['Book the hotel']],
        ]);
    });

    // As the tree keeps one among all the tasks: what is open under a finished project is still to
    // be done, and is seen where it is.
    it('keeps a task found of a hidden status for what is under it alone', () => {
        const finished = [
            task('Finished project', {
                tags: ['project'],
                status: 'done',
                children: [task('Send the receipts'), task('Write it up', { status: 'done' })],
            }),
            task('Old project', { tags: ['project'], status: 'done', children: [task('Archive it', { status: 'canceled' })] }),
            task('Area', {
                tags: ['project'],
                children: [task('Dropped project', { tags: ['project'], status: 'canceled', children: [task('Tell them')] })],
            }),
        ];
        expect(titles(savedSearchForest(finished, '#project', ['done', 'canceled']))).toEqual([
            ['Finished project', ['Send the receipts']],
            'Area',
            ['Dropped project', ['Tell them']],
        ]);
    });

    it('finds by words and tags together, and nothing with nothing to search for', () => {
        expect(titles(savedSearchForest(tree, 'talk #project', []))).toEqual([['Conference talk', ['Book the hotel', 'Slides']]]);
        expect(savedSearchForest(tree, '#', [])).toEqual([]);
    });

    it('hands back a task found with nothing taken from under it as it was', () => {
        const [talk] = savedSearchForest(tree, 'talk', []);
        expect(talk).toBe(tree[1].children![0]);
    });

    it('leaves out a tag left out with everything under it, from under the tasks found too', () => {
        expect(titles(savedSearchForest(tree, '#area -#project', []))).toEqual([
            ['My research', ['Explain the research']],
            ['Progress estimation', ['Experiment']],
            'Student research',
        ]);
        expect(titles(savedSearchForest(tree, 'research -#area', []))).toEqual([]);
        expect(titles(savedSearchForest(tree, 'hotel -#project', []))).toEqual([]);
    });

    it('lists the tree as it stands, less a tag left out, with nothing else asked for', () => {
        expect(titles(savedSearchForest(tree, '-#project', []))).toEqual([
            ['My research', [['Progress estimation', ['Experiment']], 'Explain the research']],
            'Student research',
        ]);
        expect(titles(savedSearchForest(tree, '-#area', []))).toEqual(['Old project']);
        expect(savedSearchForest(tree, '-#area', ['done'])).toEqual([]);
        expect(savedSearchForest(tree, '-#', [])).toEqual([]);
    });

    // A tag left out goes before anything is found, so what keeps a finished project is what is left
    // open under it once those carrying the tag are gone.
    it('keeps a task of a hidden status only for what a tag left out leaves under it', () => {
        const finished = [
            task('Finished project', {
                tags: ['project'],
                status: 'done',
                children: [task('Send the receipts', { tags: ['errand'] }), task('Write it up')],
            }),
            task('Old project', { tags: ['project'], status: 'done', children: [task('Archive it', { tags: ['errand'] })] }),
        ];
        expect(titles(savedSearchForest(finished, '#project -#errand', ['done']))).toEqual([['Finished project', ['Write it up']]]);
        expect(titles(savedSearchForest(finished, '-#errand', ['done']))).toEqual([['Finished project', ['Write it up']]]);
        expect(titles(savedSearchForest(finished, '#project -#errand', []))).toEqual([['Finished project', ['Write it up']], 'Old project']);
    });
});

describe('savedSearchLeavesOut', () => {
    const tree = [
        task('My research', {
            children: [task('Paper', { tags: ['Project'], children: [task('Figures')] }), task('Review')],
        }),
        task('Water the plants'),
    ];

    it('names each task carrying a tag left out, and everything under it', () => {
        expect([...savedSearchLeavesOut(tree, '#area -#project')]).toEqual(['Paper', 'Figures']);
    });

    it('names none for a search leaving nothing out', () => {
        expect(savedSearchLeavesOut(tree, '#project').size).toBe(0);
    });
});
