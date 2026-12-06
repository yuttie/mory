import { describe, expect, it } from 'vitest';

import type { TaskTreeItem } from '@/task-forest';
import { STATUS_KINDS } from '@/task';
import {
    STATUS_PRESETS,
    anyTagMatcher,
    branchIds,
    filterTaskTree,
    findsTasks,
    highlight,
    isQueryEmpty,
    parseTaskQuery,
    presetState,
    searchTerms,
    tagsMatcher,
    taskMatcher,
    titleMatches,
    titlesMatch,
    togglePreset,
} from '@/task-tree-filter';

function task(title: string | null, children?: TaskTreeItem[], status: unknown = { kind: 'todo' }): TaskTreeItem {
    const id = title ?? 'untitled';
    return {
        id,
        parent: null,
        uuid: id,
        name: null,
        path: `.tasks/${id}.md`,
        size: 0,
        mime_type: 'text/markdown',
        metadata: { task: { status } } as TaskTreeItem['metadata'],
        title,
        mtime: '',
        ...(children === undefined ? {} : { children }),
    };
}

// The task with `tags` in its frontmatter, beside its `task:` block.
function tagged(item: TaskTreeItem, tags: unknown): TaskTreeItem {
    return { ...item, metadata: { ...item.metadata, tags } as TaskTreeItem['metadata'] };
}

// The tree as titles, children nested under their parent's.
function titles(items: TaskTreeItem[]): unknown[] {
    return items.map((item) => item.children === undefined ? item.title : [item.title, titles(item.children)]);
}

describe('searchTerms', () => {
    it('splits on any white space, the ideographic space included', () => {
        expect(searchTerms('  draft\treport　会議 ')).toEqual(['draft', 'report', '会議']);
        expect(searchTerms('   ')).toEqual([]);
    });
});

describe('parseTaskQuery', () => {
    it('tells the tags asked for from the words, by a # before them', () => {
        expect(parseTaskQuery('draft #研究  report #Project')).toEqual({ words: ['draft', 'report'], tags: ['研究', 'Project'], excludedTags: [] });
    });

    it('takes the full-width ＃ an input method types for a #', () => {
        expect(parseTaskQuery('＃研究　論文')).toEqual({ words: ['論文'], tags: ['研究'], excludedTags: [] });
    });

    it('asks for nothing with a # alone, as while a tag is being typed', () => {
        expect(parseTaskQuery('# ＃')).toEqual({ words: [], tags: [], excludedTags: [] });
    });

    it('reads a # inside a word as part of it', () => {
        expect(parseTaskQuery('C# F#')).toEqual({ words: ['C#', 'F#'], tags: [], excludedTags: [] });
    });

    it('leaves out a tag by a - before its #', () => {
        expect(parseTaskQuery('#area -#project 論文')).toEqual({ words: ['論文'], tags: ['area'], excludedTags: ['project'] });
    });

    it('takes the minuses an input method types for a -, before either #', () => {
        expect(parseTaskQuery('ー＃研究 －#mory -＃私用')).toEqual({ words: [], tags: [], excludedTags: ['研究', 'mory', '私用'] });
    });

    it('asks for nothing with a - or a -# alone, as while a tag left out is being typed', () => {
        expect(parseTaskQuery('- -# ー ー＃ －')).toEqual({ words: [], tags: [], excludedTags: [] });
    });

    it('reads a - before a word, and a minus inside one, as part of it', () => {
        expect(parseTaskQuery('-draft ーー e-mail #-x')).toEqual({ words: ['-draft', 'ーー', 'e-mail'], tags: ['-x'], excludedTags: [] });
    });

    it('composes the tags as it does the words', () => {
        expect(parseTaskQuery('#\u30AB\u3099イド').tags).toEqual(['ガイド']);
    });
});

describe('tagsMatcher', () => {
    it('finds each term in one tag or another, in any case', () => {
        const matches = tagsMatcher(['project', 'ICCE']);
        expect(matches(['Project', 'ICCE 2026'])).toBe(true);
        expect(matches(['project'])).toBe(false);
    });

    it('finds a tag by a part of it, as the Files view does', () => {
        expect(tagsMatcher(['学生'])(['学生:山仲'])).toBe(true);
        expect(tagsMatcher(['学生:'])(['学生指導'])).toBe(false);
    });

    it('finds a tag written in decomposed characters by the composed ones typed', () => {
        expect(tagsMatcher(['ガイド'])(['\u30AB\u3099イドライン'])).toBe(true);
    });

    it('matches anything with no terms, and nothing without tags when asked for one', () => {
        expect(tagsMatcher([])([])).toBe(true);
        expect(tagsMatcher(['project'])([])).toBe(false);
    });
});

describe('anyTagMatcher', () => {
    it('finds any term in any tag, by a part of it in any case', () => {
        const carries = anyTagMatcher(['project', 'trip']);
        expect(carries(['area', 'Trips'])).toBe(true);
        expect(carries(['Project:fun'])).toBe(true);
        expect(carries(['area'])).toBe(false);
    });

    it('finds a tag written in decomposed characters by the composed ones typed', () => {
        expect(anyTagMatcher(['ガイド'])(['\u30AB\u3099イドライン'])).toBe(true);
    });

    // Where tagsMatcher takes every list: a tag left out of a search with none leaves nothing out.
    it('finds nothing with no terms', () => {
        expect(anyTagMatcher([])(['project'])).toBe(false);
        expect(anyTagMatcher([])([])).toBe(false);
    });
});

describe('isQueryEmpty and findsTasks', () => {
    it('take a tag left out for something asked of the tasks, though not for any task to find', () => {
        const excluding = parseTaskQuery('-#project');
        expect(isQueryEmpty(excluding)).toBe(false);
        expect(findsTasks(excluding)).toBe(false);
        expect(findsTasks(parseTaskQuery('-#project #area'))).toBe(true);
        expect(findsTasks(parseTaskQuery('-#project draft'))).toBe(true);
        expect(isQueryEmpty(parseTaskQuery('- -# ー＃'))).toBe(true);
    });
});

describe('taskMatcher', () => {
    it('needs the words in the title and the tags among its own', () => {
        const report = tagged(task('Write the report'), ['project', 'research']);
        expect(taskMatcher(parseTaskQuery('report #project'))(report)).toBe(true);
        expect(taskMatcher(parseTaskQuery('report #teaching'))(report)).toBe(false);
        expect(taskMatcher(parseTaskQuery('draft #project'))(report)).toBe(false);
    });

    it('takes only the text items of a tags list, as every view does', () => {
        expect(taskMatcher(parseTaskQuery('#2026'))(tagged(task('Trip'), [2026]))).toBe(false);
        expect(taskMatcher(parseTaskQuery('#trip'))(tagged(task('Trip'), 'trip'))).toBe(false);
        expect(taskMatcher(parseTaskQuery('#trip'))(tagged(task('Trip'), ['trip', null]))).toBe(true);
    });
});

describe('titleMatches', () => {
    it('needs every term, in any case and any order', () => {
        expect(titleMatches('Write the Quarterly Report', ['report', 'QUARTER'])).toBe(true);
        expect(titleMatches('Write the Quarterly Report', ['report', 'annual'])).toBe(false);
    });

    it('reads a term as text, not as a pattern', () => {
        expect(titleMatches('Fix a+b (again)', ['a+b', '(again)'])).toBe(true);
        expect(titleMatches('Fix aab', ['a+b'])).toBe(false);
    });

    it('finds a title written in decomposed characters by the composed ones typed', () => {
        // ガ written as カ and its voicing mark apart, and é as e and its accent.
        expect(titleMatches('\u30AB\u3099イドライン', ['ガイド'])).toBe(true);
        expect(titleMatches('Cafe\u0301 menu', ['café'])).toBe(true);
        expect(titleMatches('ガイドライン', [searchTerms('\u30AB\u3099イド')[0]])).toBe(true);
    });

    it('finds nothing in a task with no title', () => {
        expect(titleMatches(null, ['draft'])).toBe(false);
    });
});

describe('titlesMatch', () => {
    it('finds each term in one title or another', () => {
        expect(titlesMatch(['Budget', 'Annual Report'], ['report', 'BUDGET'])).toBe(true);
        expect(titlesMatch(['Budget', 'Annual Report'], ['report', 'draft'])).toBe(false);
    });

    it('never finds a term across two titles', () => {
        expect(titlesMatch(['Annual', 'Report'], ['alrep'])).toBe(false);
    });

    it('reads a missing title as empty, and matches anything with no terms', () => {
        expect(titlesMatch(['Budget', null], ['budget'])).toBe(true);
        expect(titlesMatch([null], ['budget'])).toBe(false);
        expect(titlesMatch([], [])).toBe(true);
    });

    it('finds a title written in decomposed characters by the composed ones typed', () => {
        expect(titlesMatch(['会議', '\u30AB\u3099イドライン'], ['ガイド', '会議'])).toBe(true);
    });
});

describe('highlight', () => {
    it('marks every occurrence of each term, overlapping ones included', () => {
        expect(highlight('Banana band', ['ana', 'BAND'])).toEqual([
            { text: 'B', match: false },
            { text: 'anana', match: true },
            { text: ' ', match: false },
            { text: 'band', match: true },
        ]);
    });

    it('merges the occurrences of terms that overlap', () => {
        expect(highlight('Banana', ['ban', 'nan'])).toEqual([
            { text: 'Banan', match: true },
            { text: 'a', match: false },
        ]);
    });

    it('marks the title as written where lowercasing would change its length', () => {
        // `İ` lowercases to two code units, which would shift every position after it.
        expect(highlight('İstanbul trip', ['trip'])).toEqual([
            { text: 'İstanbul ', match: false },
            { text: 'trip', match: true },
        ]);
    });

    it('marks a title written in decomposed characters as it is drawn, composed', () => {
        expect(highlight('\u30AB\u3099イドライン', ['ガイド'])).toEqual([
            { text: 'ガイド', match: true },
            { text: 'ライン', match: false },
        ]);
    });

    // Searching on from inside the pair of code units such a character is would find it again, so
    // a regression hangs this test rather than fails it.
    it('keeps a character outside the Basic Multilingual Plane whole', () => {
        expect(highlight('🎉 party', ['🎉'])).toEqual([
            { text: '🎉', match: true },
            { text: ' party', match: false },
        ]);
    });

    it('marks the whole of what is drawn as one character', () => {
        // A family emoji is three joined by zero-width joiners.
        expect(highlight('👨\u200D👩\u200D👧 trip', ['👨'])).toEqual([
            { text: '👨\u200D👩\u200D👧', match: true },
            { text: ' trip', match: false },
        ]);
    });
});

describe('filterTaskTree', () => {
    const tree = [
        task('Launch', [
            task('Write the announcement'),
            task('Ship', [
                task('Build the release'),
                task('Write release notes'),
            ]),
        ]),
        task('Water the plants'),
        task('Write to the landlord'),
        task('Expense report'),
    ];

    it('hands back the tree it was given when there is nothing to search for', () => {
        const whole = filterTaskTree(tree, { query: ' ', hiddenStatuses: [] });
        expect(whole.items).toBe(tree);
        expect(whole.found).toBe(filterTaskTree(tree, { query: '', hiddenStatuses: [] }).found);
    });

    it('keeps the tasks found and everything above them', () => {
        expect(titles(filterTaskTree(tree, { query: 'write', hiddenStatuses: [] }).items)).toEqual([
            ['Launch', ['Write the announcement', ['Ship', ['Write release notes']]]],
            'Write to the landlord',
        ]);
    });

    it('draws a task found as a leaf when none of its subtasks is', () => {
        const [launch] = filterTaskTree(tree, { query: 'launch', hiddenStatuses: [] }).items;
        expect(launch.title).toBe('Launch');
        expect(launch).not.toHaveProperty('children');
    });

    it('leaves out the tasks of a hidden status, at any depth, unless one under them is kept', () => {
        const statuses = [
            task('Done project', [
                task('Done step', undefined, { kind: 'done' }),
                task('Open step'),
            ], { kind: 'done' }),
            task('Open project', [
                task('Canceled step', undefined, { kind: 'canceled' }),
            ]),
            task('Finished project', [
                task('Last step', undefined, { kind: 'done' }),
            ], { kind: 'done' }),
            task('Done chore', undefined, { kind: 'done' }),
        ];
        expect(titles(filterTaskTree(statuses, { query: '', hiddenStatuses: ['done', 'canceled'] }).items)).toEqual([
            ['Done project', ['Open step']],
            'Open project',
        ]);
    });

    it('files a task naming no status in the backlog, and never hides one naming no known status', () => {
        const statuses = [
            task('Unsorted', undefined, null),
            task('Misspelt', undefined, { kind: 'finished' }),
            task('Garbled', undefined, 'done'),
        ];
        expect(titles(filterTaskTree(statuses, { query: '', hiddenStatuses: ['backlog', 'done'] }).items)).toEqual([
            'Misspelt',
        ]);
        expect(titles(filterTaskTree(statuses, { query: '', hiddenStatuses: ['done'] }).items)).toEqual([
            'Unsorted',
            'Misspelt',
            'Garbled',
        ]);
    });

    it('keeps only the tasks both the search and the statuses let through', () => {
        const both = [
            task('Write the draft'),
            task('Write the summary', undefined, { kind: 'done' }),
            task('Read the paper'),
        ];
        expect(titles(filterTaskTree(both, { query: 'write', hiddenStatuses: ['done'] }).items)).toEqual(['Write the draft']);
    });

    it('tells the tasks found from those kept for what is under them', () => {
        const nested = [
            task('Release plan', [task('Write release notes')]),
            task('Release notes', [task('Proofread the release notes')], { kind: 'done' }),
            task('Send the release notes'),
        ];
        expect([...filterTaskTree(nested, { query: 'release notes', hiddenStatuses: ['done'] }).found]).toEqual([
            'Write release notes',
            'Proofread the release notes',
            'Send the release notes',
        ]);
    });

    it('hands back a leaf it keeps as it was', () => {
        const leaf = task('Write the draft');
        expect(filterTaskTree([leaf], { query: 'draft', hiddenStatuses: [] }).items[0]).toBe(leaf);
    });

    it('finds a task by its own tags, kept where it lives, and not the tasks under it', () => {
        const research = [
            task('My research', [
                tagged(task('Progress estimation', [task('Run the experiment')]), ['project']),
                task('Explain the research'),
            ]),
            tagged(task('Conference talk', [task('Book the hotel')]), ['Project', 'trip']),
            task('Water the plants'),
        ];
        const filtered = filterTaskTree(research, { query: '#project', hiddenStatuses: [] });
        expect(titles(filtered.items)).toEqual([
            ['My research', ['Progress estimation']],
            'Conference talk',
        ]);
        expect([...filtered.found]).toEqual(['Progress estimation', 'Conference talk']);
        expect(titles(filterTaskTree(research, { query: 'talk #trip', hiddenStatuses: [] }).items)).toEqual(['Conference talk']);
        expect(filterTaskTree(research, { query: 'hotel #trip', hiddenStatuses: [] }).items).toEqual([]);
    });

    it('hands back the tree it was given for a # alone', () => {
        expect(filterTaskTree(tree, { query: '#', hiddenStatuses: [] }).items).toBe(tree);
        expect(filterTaskTree(tree, { query: '-#', hiddenStatuses: [] }).items).toBe(tree);
    });

    describe('with a tag left out', () => {
        const research = [
            tagged(task('My research', [
                tagged(task('Progress estimation', [task('Run the experiment')]), ['project']),
                task('Review the literature'),
            ]), ['area']),
            task('Student research', [
                tagged(task('Conference talk', [task('Book the hotel')]), ['Project', 'trip']),
            ]),
            task('Water the plants'),
        ];

        it('leaves out each task carrying it, with everything under it, and finds none of the rest more than another', () => {
            const filtered = filterTaskTree(research, { query: '-#project', hiddenStatuses: [] });
            expect(titles(filtered.items)).toEqual([
                ['My research', ['Review the literature']],
                'Student research',
                'Water the plants',
            ]);
            expect(filtered.found.size).toBe(0);
        });

        it('keeps the rows it leaves as they were, and the tree whole when it carries none of it', () => {
            const filtered = filterTaskTree(research, { query: '-#project', hiddenStatuses: [] });
            expect(filtered.items[2]).toBe(research[2]);
            expect(filterTaskTree(research, { query: '-#nothing', hiddenStatuses: [] }).items).toBe(research);
        });

        it('finds what is asked for among the tasks it leaves', () => {
            const filtered = filterTaskTree(research, { query: 'research -#area', hiddenStatuses: [] });
            expect(titles(filtered.items)).toEqual(['Student research']);
            expect([...filtered.found]).toEqual(['Student research']);
            expect(titles(filterTaskTree(research, { query: '#trip -#project', hiddenStatuses: [] }).items)).toEqual([]);
            expect(titles(filterTaskTree(research, { query: 'hotel -#trip', hiddenStatuses: [] }).items)).toEqual([]);
        });

        it('leaves out a task at the top for a tag on a task above it that the tree does not draw', () => {
            // As a saved search lists the tasks it finds: the tags above each, given for those at
            // the top alone.
            const listed = [research[0].children![0], research[1].children![0], research[2]];
            const above = new Map([['Progress estimation', ['area']], ['Book the hotel', ['area']]]);
            const filtered = filterTaskTree(listed, {
                query: '-#area',
                hiddenStatuses: [],
                tagsAbove: (item) => above.get(item.uuid) ?? [],
            });
            expect(titles(filtered.items)).toEqual([['Conference talk', ['Book the hotel']], 'Water the plants']);
            expect(filterTaskTree(listed, { query: '-#area', hiddenStatuses: [] }).items).toBe(listed);
        });

        it('leaves out the statuses hidden as well, a task kept only for what is under it found by neither', () => {
            const waiting = [
                task('My research', [
                    tagged(task('Progress estimation', [task('Run the experiment', undefined, { kind: 'waiting' })]), ['project']),
                    task('Review the literature', undefined, { kind: 'waiting' }),
                ]),
                task('Water the plants'),
            ];
            const filtered = filterTaskTree(waiting, { query: '-#project', hiddenStatuses: ['todo'] });
            expect(titles(filtered.items)).toEqual([['My research', ['Review the literature']]]);
            expect([...filtered.found]).toEqual(['Review the literature']);
        });
    });
});

describe('branchIds', () => {
    it('names every row holding others, at any depth', () => {
        const filtered = filterTaskTree([task('A', [task('B', [task('C')]), task('D')])], { query: 'c', hiddenStatuses: [] });
        expect(branchIds(filtered.items)).toEqual(['A', 'B']);
    });
});

describe('STATUS_PRESETS', () => {
    it('puts every status in exactly one group', () => {
        const grouped: string[] = STATUS_PRESETS.flatMap((preset) => preset.kinds);
        expect(new Set(grouped).size).toBe(grouped.length);
        expect(STATUS_KINDS.filter((kind) => !grouped.includes(kind))).toEqual([]);
    });
});

describe('presetState', () => {
    it('tells a group shown, hidden or partly shown', () => {
        expect(presetState([], ['done', 'canceled'])).toBe('shown');
        expect(presetState(['backlog'], ['done', 'canceled'])).toBe('shown');
        expect(presetState(['canceled', 'done'], ['done', 'canceled'])).toBe('hidden');
        expect(presetState(['done'], ['done', 'canceled'])).toBe('mixed');
    });
});

describe('togglePreset', () => {
    it('hides a group all shown, keeping the other statuses hidden', () => {
        expect(togglePreset(['backlog'], ['done', 'canceled'])).toEqual(['backlog', 'done', 'canceled']);
    });

    it('shows a group hidden or partly shown, whole', () => {
        expect(togglePreset(['done', 'backlog', 'canceled'], ['done', 'canceled'])).toEqual(['backlog']);
        expect(togglePreset(['blocked', 'todo'], ['waiting', 'blocked'])).toEqual(['todo']);
    });
});
