<template>
    <!-- Not a v-overlay: Vuetify puts an overlay opened over another just above it, and keeps it
         there once the other is gone. This one lies beneath the app bar and the drawer, to leave
         them usable while a view loads, so a menu or a dialog opened meanwhile would come out
         under them, out of reach. -->
    <v-fade-transition>
        <div
            v-if="active"
            class="view-loading-indicator d-flex align-center justify-center"
        >
            <v-progress-circular
                indeterminate
                color="blue-grey-lighten-3"
                size="64"
            />
        </div>
    </v-fade-transition>
</template>

<script lang="ts" setup>
defineProps<{
    active: boolean;
}>();
</script>

<style scoped>
/* Over the whole view, so that nothing in it is pressed before it is what will be there. */
.view-loading-indicator {
    position: fixed;
    inset: 0;
    z-index: 10;
}
</style>
