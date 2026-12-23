import { computed, watch, type ComputedRef } from 'vue';

import type { FrontmatterNote } from '@/frontmatter-note';
import { useCalendarsStore } from '@/stores/calendars';
import { useZoneStore } from '@/stores/zone';

// What the editor has to know to help write the frontmatter of the note at `path`. The categories
// are read afresh for each note, as the views that show them do: one configured since would
// otherwise be marked as unknown.
export function useFrontmatterNote(path: () => string): ComputedRef<FrontmatterNote> {
    const calendars = useCalendarsStore();
    const zones = useZoneStore();

    watch(path, () => {
        calendars.loadConfiguration().catch(() => {
            // Then no category is known, and none is checked. The Calendar and the health page say
            // what is wrong with the file.
        });
    }, { immediate: true });

    return computed(() => ({
        path: path(),
        zone: zones.zone,
        categories: calendars.categoryMap,
        alarmDefaults: calendars.alarmDefaults,
    }));
}
