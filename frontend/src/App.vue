<template>
    <v-app id="app" ref="app">
        <v-main v-if="appStore.serviceWorkerConfigured">
            <v-container fluid class="pa-0" style="height: 100%;">
                <router-view v-slot="{ Component }">
                    <component
                        v-bind:is="Component"
                        v-if="!(!appStore.hasToken && !routerViewEl)"
                        v-on:tokenExpired="tokenExpired"
                        class="router-view"
                        ref="routerViewEl"
                    />
                </router-view>
            </v-container>
        </v-main>

        <template v-if="isDev">
            <v-alert
                v-for="error of errors"
                v-bind:key="error.id"
                type="error"
                closable
                style="z-index: 100; margin-bottom: 2px;"
            >{{ error.message }}</v-alert>
        </template>
        <!-- Navigation drawer from `md` up, where the screen has room to give it a column of
             its own. Below that it would take a quarter of the width from the view, so the one
             below stands in and slides over the view instead. -->
        <!-- The rail holds one row between the insets: 8 + 32 + 8, the metrics `vuetify.css`
             names. A prop cannot read a custom property, so the sum is written out. -->
        <v-navigation-drawer
            v-if="$vuetify.display.mdAndUp"
            v-bind:rail="miniMainSidebar"
            rail-width="48"
            permanent
            class="rail-drawer"
        >
            <div class="d-flex flex-column h-100">
                <v-list class="flex-grow-0 flex-shrink-0">
                    <!-- The rail is too narrow for a control beside the logo, so the logo becomes
                         one: hovering it swaps the nav icon in, and the open drawer carries the
                         button that collapses it again at its right. -->
                    <v-list-item
                        title="mory"
                        v-bind:link="miniMainSidebar"
                        v-bind:class="{ 'drawer-header--rail': miniMainSidebar }"
                        v-bind:aria-label="miniMainSidebar ? 'Open the navigation drawer' : undefined"
                        v-on:click="miniMainSidebar = false"
                    >
                        <template v-slot:prepend>
                            <div class="logo-swap">
                                <v-img
                                    src="/img/logo.svg"
                                    aspect-ratio="1"
                                    class="logo-swap__logo"
                                ></v-img>
                                <v-icon class="logo-swap__icon">{{ mdiForwardburger }}</v-icon>
                            </div>
                        </template>
                        <template v-slot:append>
                            <!-- The click would otherwise bubble to the row above, whose own
                                 handler opens the drawer it has just collapsed. -->
                            <v-icon-btn
                                v-if="!miniMainSidebar"
                                v-bind:icon="mdiBackburger"
                                variant="text"
                                title="Collapse the navigation drawer"
                                v-on:click.stop="miniMainSidebar = true"
                            ></v-icon-btn>
                        </template>
                    </v-list-item>
                </v-list>

                <v-divider></v-divider>

                <v-list
                    class="flex-grow-0 flex-shrink-0"
                >
                    <v-list-item
                        variant="text"
                        title="Enable notification"
                        base-color="error"
                        v-if="needRequestForNotificationPermission"
                        v-bind:prepend-icon="mdiBell"
                        v-on:click="requestNotificationPermission"
                    ></v-list-item>
                    <IndexingStopsItem
                        v-if="indexingStops.length > 0"
                        v-bind:stops="indexingStops"
                    />
                    <v-menu location="right">
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                variant="text"
                                title="Add"
                                v-bind="props"
                                v-bind:prepend-icon="mdiPlus"
                            ></v-list-item>
                        </template>
                        <v-list>
                            <v-list-subheader>Create</v-list-subheader>
                            <v-list-item to="/create" v-bind:prepend-icon="mdiFileOutline" title="New note"></v-list-item>
                            <v-list-item
                                v-if="openNotePath !== null"
                                v-bind:to="{ name: 'Create', query: { from: openNotePath } }"
                                v-bind:prepend-icon="mdiFileMultipleOutline"
                                title="Copy of this note"
                            ></v-list-item>
                            <v-list-item
                                v-if="parentNotePath !== null"
                                v-bind:to="{ name: 'Create', query: { parent: parentNotePath } }"
                                v-bind:prepend-icon="mdiSubdirectoryArrowRight"
                                title="New child note"
                            ></v-list-item>
                            <v-list-item
                                v-bind:prepend-icon="mdiCheckboxMarkedOutline"
                                title="New task"
                                v-on:click="openNewTaskDialog"
                            ></v-list-item>
                            <v-list-item
                                v-bind:prepend-icon="mdiFormatListChecks"
                                title="Quick add tasks"
                                v-on:click="openQuickAddDialog"
                            ></v-list-item>
                            <v-list-subheader>Templates</v-list-subheader>
                            <TemplateMenuItem
                                v-for="path in templates"
                                v-bind:key="path"
                                v-bind:path="path"
                                v-bind:parent="parentNotePath"
                            ></TemplateMenuItem>
                        </v-list>
                    </v-menu>
                    <v-menu
                        v-bind:close-on-content-click="false"
                        v-model="uploadMenuIsVisible"
                        location="right"
                    >
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                variant="text"
                                title="Upload file"
                                v-bind="props"
                            >
                                <template v-slot:prepend>
                                    <v-badge
                                        v-bind:color="uploadListBadgeColor"
                                        v-bind:model-value="uploadList.length > 0"
                                    >
                                        <template v-slot:badge>
                                            <!-- The global 20px would be an inline size, which beats
                                                 the badge's own icon size; a named size is a class,
                                                 which the badge's rule outranks. -->
                                            <v-icon>
                                                {{ uploadListBadgeIcon }}
                                            </v-icon>
                                        </template>
                                        <v-icon>{{ mdiCloudUploadOutline }}</v-icon>
                                    </v-badge>
                                </template>
                            </v-list-item>
                        </template>
                        <v-card>
                            <v-list>
                                <v-list-item
                                    v-bind:prepend-icon="mdiUpload"
                                    title="Upload"
                                    v-on:click="chooseFile"
                                ></v-list-item>
                            </v-list>
                            <v-divider v-if="uploadList.length > 0"></v-divider>
                            <v-list
                                v-if="uploadList.length > 0"
                            >
                                <v-list-subheader>Uploaded files</v-list-subheader>
                                <v-list-item
                                    v-for="entry of uploadList"
                                    v-bind:key="entry.uuid"
                                    v-bind:title="entry.filename"
                                    v-bind:lines="entry.status === 'error' ? false : undefined"
                                    v-on:click="copyUploadedPath(entry)"
                                    style="white-space: nowrap;"
                                >
                                    <template v-slot:prepend>
                                        <v-icon
                                            v-bind:color="uploadStatusColor(entry.status)"
                                        >{{ uploadStatusIcon(entry.status) }}</v-icon>
                                    </template>
                                    <template
                                        v-if="entry.status === 'error'"
                                        #subtitle
                                    >
                                        <!-- The name stays on one line, but the reason wraps,
                                             unclamped (`lines` above), rather than widening the
                                             menu past the screen or losing what to do to an
                                             ellipsis. -->
                                        <span style="white-space: normal;">{{ entry.statusMessage }}</span>
                                    </template>
                                </v-list-item>
                                <v-list-item
                                    v-bind:prepend-icon="mdiBroom"
                                    title="Clear all"
                                    v-on:click="cleanUploadList"
                                ></v-list-item>
                            </v-list>
                        </v-card>
                    </v-menu>
                </v-list>

                <v-divider></v-divider>

                <v-list
                    class="flex-grow-0 flex-shrink-0"
                >
                    <v-list-item color="primary" to="/"           v-bind:prepend-icon="mdiHomeOutline"                   title="Home"    ></v-list-item>
                    <v-list-item color="primary" to="/calendar"   v-bind:prepend-icon="mdiCalendarOutline"               title="Calendar"></v-list-item>
                    <v-list-item color="primary" to="/tasks-next" v-bind:prepend-icon="mdiCheckboxMultipleMarkedOutline" title="Tasks"   ></v-list-item>
                    <v-list-item color="primary" to="/files"      v-bind:prepend-icon="mdiFolderOutline"                 title="Files"   ></v-list-item>
                    <v-list-item color="primary" to="/search"     v-bind:prepend-icon="mdiMagnify"                       title="Search"  ></v-list-item>
                </v-list>

                <v-divider></v-divider>

                <v-fade-transition>
                    <v-list
                        v-show="!miniMainSidebar"
                        class="flex-shrink-1 overflow-y-auto"
                    >
                        <v-list-subheader>Notes</v-list-subheader>
                        <NoteTree />
                    </v-list>
                </v-fade-transition>

                <v-spacer></v-spacer>

                <v-divider></v-divider>

                <v-list class="flex-shrink-0">
                    <v-menu location="top">
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                v-bind="props"
                                v-bind:title="username ?? undefined"
                                v-bind:subtitle="email ?? undefined"
                                class="account-item"
                            >
                                <template v-slot:prepend>
                                    <Gravatar
                                        v-bind:email="email"
                                        v-bind:size="20"
                                    ></Gravatar>
                                </template>
                            </v-list-item>
                        </template>
                        <v-card>
                            <v-list>
                                <v-list-item to="/tasks" v-bind:prepend-icon="mdiCheckboxMultipleMarkedOutline" title="Tasks (deprecated)"></v-list-item>
                                <v-list-item
                                    v-bind:prepend-icon="mdiCogOutline"
                                    title="Config"
                                    v-on:click="openConfigDialog"
                                />
                                <HealthMenuItem />
                                <v-list-item to="/about" v-bind:prepend-icon="mdiInformationOutline" title="About"></v-list-item>
                                <v-divider></v-divider>
                                <v-list-item v-bind:prepend-icon="mdiLogout" title="Logout" v-on:click="appStore.signOut()"></v-list-item>
                            </v-list>
                        </v-card>
                    </v-menu>
                </v-list>
            </div>
        </v-navigation-drawer>

        <!-- Navigation drawer below `md` -->
        <v-navigation-drawer
            v-else
            temporary
            v-model="mobileDrawer"
        >
            <div class="d-flex flex-column h-100">
                <v-list
                    class="flex-grow-0 flex-shrink-0"
                >
                    <v-list-item title="mory">
                        <template v-slot:prepend>
                            <v-img
                                src="/img/logo.svg"
                                aspect-ratio="1"
                                class="drawer-logo"
                            ></v-img>
                        </template>
                        <template v-slot:append>
                            <v-icon-btn
                                v-bind:icon="mdiBackburger"
                                variant="text"
                                title="Close the navigation drawer"
                                v-on:click="mobileDrawer = false"
                            ></v-icon-btn>
                        </template>
                    </v-list-item>
                </v-list>

                <v-divider></v-divider>

                <v-list
                    class="flex-grow-0 flex-shrink-0"
                >
                    <v-list-item
                        variant="text"
                        title="Enable notification"
                        base-color="error"
                        v-if="needRequestForNotificationPermission"
                        v-bind:prepend-icon="mdiBell"
                        v-on:click="requestNotificationPermission"
                    ></v-list-item>
                    <IndexingStopsItem
                        v-if="indexingStops.length > 0"
                        v-bind:stops="indexingStops"
                        location="bottom"
                    />
                    <v-menu location="right">
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                variant="text"
                                title="Add"
                                v-bind="props"
                                v-bind:prepend-icon="mdiPlus"
                            ></v-list-item>
                        </template>
                        <v-list>
                            <v-list-subheader>Create</v-list-subheader>
                            <v-list-item to="/create" v-bind:prepend-icon="mdiFileOutline" title="New note"></v-list-item>
                            <v-list-item
                                v-if="openNotePath !== null"
                                v-bind:to="{ name: 'Create', query: { from: openNotePath } }"
                                v-bind:prepend-icon="mdiFileMultipleOutline"
                                title="Copy of this note"
                            ></v-list-item>
                            <v-list-item
                                v-if="parentNotePath !== null"
                                v-bind:to="{ name: 'Create', query: { parent: parentNotePath } }"
                                v-bind:prepend-icon="mdiSubdirectoryArrowRight"
                                title="New child note"
                            ></v-list-item>
                            <v-list-item
                                v-bind:prepend-icon="mdiCheckboxMarkedOutline"
                                title="New task"
                                v-on:click="openNewTaskDialog"
                            ></v-list-item>
                            <v-list-item
                                v-bind:prepend-icon="mdiFormatListChecks"
                                title="Quick add tasks"
                                v-on:click="openQuickAddDialog"
                            ></v-list-item>
                            <v-list-subheader>Templates</v-list-subheader>
                            <TemplateMenuItem
                                v-for="path in templates"
                                v-bind:key="path"
                                v-bind:path="path"
                                v-bind:parent="parentNotePath"
                            ></TemplateMenuItem>
                        </v-list>
                    </v-menu>
                    <v-menu
                        v-bind:close-on-content-click="false"
                        v-model="uploadMenuIsVisible"
                        location="right"
                    >
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                variant="text"
                                title="Upload file"
                                v-bind="props"
                            >
                                <template v-slot:prepend>
                                    <v-badge
                                        v-bind:color="uploadListBadgeColor"
                                        v-bind:model-value="uploadList.length > 0"
                                    >
                                        <template v-slot:badge>
                                            <!-- The global 20px would be an inline size, which beats
                                                 the badge's own icon size; a named size is a class,
                                                 which the badge's rule outranks. -->
                                            <v-icon>
                                                {{ uploadListBadgeIcon }}
                                            </v-icon>
                                        </template>
                                        <v-icon>{{ mdiCloudUploadOutline }}</v-icon>
                                    </v-badge>
                                </template>
                            </v-list-item>
                        </template>
                        <v-card>
                            <v-list>
                                <v-list-item
                                    v-bind:prepend-icon="mdiUpload"
                                    title="Upload"
                                    v-on:click="chooseFile"
                                ></v-list-item>
                            </v-list>
                            <v-divider v-if="uploadList.length > 0"></v-divider>
                            <v-list
                                v-if="uploadList.length > 0"
                            >
                                <v-list-subheader>Uploaded files</v-list-subheader>
                                <v-list-item
                                    v-for="entry of uploadList"
                                    v-bind:key="entry.uuid"
                                    v-bind:title="entry.filename"
                                    v-bind:lines="entry.status === 'error' ? false : undefined"
                                    v-on:click="copyUploadedPath(entry)"
                                    style="white-space: nowrap;"
                                >
                                    <template v-slot:prepend>
                                        <v-icon
                                            v-bind:color="uploadStatusColor(entry.status)"
                                        >{{ uploadStatusIcon(entry.status) }}</v-icon>
                                    </template>
                                    <template
                                        v-if="entry.status === 'error'"
                                        #subtitle
                                    >
                                        <!-- The name stays on one line, but the reason wraps,
                                             unclamped (`lines` above), rather than widening the
                                             menu past the screen or losing what to do to an
                                             ellipsis. -->
                                        <span style="white-space: normal;">{{ entry.statusMessage }}</span>
                                    </template>
                                </v-list-item>
                                <v-list-item
                                    v-bind:prepend-icon="mdiBroom"
                                    title="Clear all"
                                    v-on:click="cleanUploadList"
                                ></v-list-item>
                            </v-list>
                        </v-card>
                    </v-menu>
                </v-list>

                <v-divider></v-divider>

                <v-list
                    class="flex-grow-0 flex-shrink-0"
                >
                    <v-list-item color="primary" to="/"           v-bind:prepend-icon="mdiHomeOutline"                   title="Home"    ></v-list-item>
                    <v-list-item color="primary" to="/calendar"   v-bind:prepend-icon="mdiCalendarOutline"               title="Calendar"></v-list-item>
                    <v-list-item color="primary" to="/tasks-next" v-bind:prepend-icon="mdiCheckboxMultipleMarkedOutline" title="Tasks"   ></v-list-item>
                    <v-list-item color="primary" to="/files"      v-bind:prepend-icon="mdiFolderOutline"                 title="Files"   ></v-list-item>
                    <v-list-item color="primary" to="/search"     v-bind:prepend-icon="mdiMagnify"                       title="Search"  ></v-list-item>
                </v-list>

                <v-divider></v-divider>

                <v-list
                    class="flex-shrink-1 overflow-y-auto"
                >
                    <NoteTree />
                </v-list>

                <v-spacer />

                <v-divider></v-divider>

                <v-list
                    class="flex-shrink-0"
                >
                    <v-menu location="top">
                        <template v-slot:activator="{ props }">
                            <v-list-item
                                v-bind="props"
                                v-bind:title="username ?? undefined"
                                v-bind:subtitle="email ?? undefined"
                                class="account-item"
                            >
                                <template v-slot:prepend>
                                    <Gravatar
                                        v-bind:email="email"
                                        v-bind:size="20"
                                    ></Gravatar>
                                </template>
                            </v-list-item>
                        </template>
                        <v-card>
                            <v-list>
                                <v-list-item to="/tasks" v-bind:prepend-icon="mdiCheckboxMultipleMarkedOutline" title="Tasks (deprecated)"></v-list-item>
                                <v-list-item
                                    v-bind:prepend-icon="mdiCogOutline"
                                    title="Config"
                                    v-on:click="openConfigDialog"
                                />
                                <HealthMenuItem />
                                <v-list-item to="/about" v-bind:prepend-icon="mdiInformationOutline" title="About"></v-list-item>
                                <v-divider></v-divider>
                                <v-list-item v-bind:prepend-icon="mdiLogout" title="Logout" v-on:click="appStore.signOut()"></v-list-item>
                            </v-list>
                        </v-card>
                    </v-menu>
                </v-list>
            </div>
        </v-navigation-drawer>

        <v-app-bar
            scroll-behavior="elevate"
            color="white"
        >
            <!-- Below `md` the drawer is gone from the screen once closed, so the icon that opens
                 it stays here. Above that the drawer is always in view and carries its own
                 controls. -->
            <v-app-bar-nav-icon
                v-if="$vuetify.display.smAndDown"
                v-on:click="mobileDrawer = !mobileDrawer"
                class="ml-2"
            />
            <!-- The route's name less what tells its addresses apart: TasksNextWithParams and
                 TasksNextInView are both the tasks. -->
            <v-toolbar-title v-if="appStore.appBarClaims === 0">
                {{ $route.name?.replace(/(?:With|In)[A-Z].*$/, '') ?? '' }}
            </v-toolbar-title>
            <!-- Where a view puts its own controls, through <AppBarContent>. It draws no box of its
                 own, so what lands here is laid out as the toolbar's own children are. Only
                 Vuetify's spacing, written as `.v-toolbar__content > …`, misses them: a view
                 spaces its controls from the edges and gives a title its margin itself. -->
            <div
                id="app-bar-content"
                class="app-bar-content"
            />
            <!-- The drawer is hidden below `md`, so point at the indexing notice it holds. -->
            <v-icon-btn
                v-bind:icon="mdiAlertCircleOutline"
                v-if="$vuetify.display.smAndDown && indexingStops.length > 0"
                color="error"
                title="Indexing stopped"
                v-on:click="mobileDrawer = true"
            ></v-icon-btn>
        </v-app-bar>

        <input type="file" multiple class="d-none" ref="fileInputEl">

        <NewTaskDialog v-model="newTaskDialogIsVisible" />
        <QuickAddTasksDialog v-model="quickAddDialogIsVisible" />
        <ConfigDialog
            v-if="appStore.hasToken"
            v-model="configDialogIsVisible"
            v-on:after-leave="focusConfigActivator"
        />
        <FileSearchDialog v-if="appStore.hasToken" />
        <!-- One at a time, each until its reader has taken it or let it go. The next takes its place
             at once, so the second click of a double click lands on that one, which nobody has read
             yet, and does nothing. -->
        <v-snackbar
            v-for="answer in appStore.hasToken ? appStore.lateAnswers.slice(0, 1) : []"
            v-bind:key="answer.id"
            model-value
            timeout="-1"
        >
            {{ answer.message }}
            <template #actions>
                <v-btn
                    v-if="answer.content"
                    variant="text"
                    v-on:click="$event.detail > 1 || copyLateAnswer(answer.id, answer.content)"
                >
                    Copy
                </v-btn>
                <v-btn
                    variant="text"
                    v-on:click="$event.detail > 1 || appStore.letGoOfLateAnswer(answer.id)"
                >
                    Close
                </v-btn>
            </template>
        </v-snackbar>

        <div v-if="!appStore.hasToken" class="login-overlay">
            <div class="form">
                <v-alert type="error" v-show="appStore.loginError">
                    {{ appStore.loginError }}
                </v-alert>
                <v-icon class="mx-auto">{{ mdiLock }}</v-icon>
                <h2>Login</h2>
                <form>
                    <v-text-field
                        v-on:keydown.enter="appStore.login(loginUsername, loginPassword)"
                        v-model="loginUsername"
                        label="Username"
                        name="username"
                        autocomplete="username"
                        type="text"
                        autofocus
                        variant="outlined"
                    ></v-text-field>
                    <v-text-field
                        v-on:keydown.enter="appStore.login(loginUsername, loginPassword)"
                        v-model="loginPassword"
                        label="Password"
                        name="password"
                        autocomplete="current-password"
                        type="password"
                        variant="outlined"
                    ></v-text-field>
                    <v-btn
                        v-bind:loading="appStore.isLoggingIn"
                        v-on:click="appStore.login(loginUsername, loginPassword)"
                        color="primary"
                        block
                    >Login</v-btn>
                </form>
            </div>
        </div>
    </v-app>
</template>

<script lang="ts" setup>
import { ref, computed, watch, onMounted, onUnmounted } from 'vue';

import { useRoute, useRouter } from 'vue-router';

import {
    mdiAlertCircleOutline,
    mdiAutorenew,
    mdiBackburger,
    mdiBell,
    mdiBroom,
    mdiCalendarOutline,
    mdiCheck,
    mdiCheckboxMarkedOutline,
    mdiCheckboxMultipleMarkedOutline,
    mdiCloudUploadOutline,
    mdiCogOutline,
    mdiExclamationThick,
    mdiFileMultipleOutline,
    mdiFileOutline,
    mdiFolderOutline,
    mdiFormatListChecks,
    mdiForwardburger,
    mdiHelp,
    mdiHomeOutline,
    mdiInformationOutline,
    mdiLock,
    mdiLogout,
    mdiMagnify,
    mdiPlus,
    mdiSubdirectoryArrowRight,
    mdiUpload,
} from '@mdi/js';
import axios from 'axios';

import { useAppStore } from '@/stores/app';

import { loadConfigValue, saveConfigValue } from '@/config';
import type { Claim, IndexingStop, ListEntry2, UploadEntry } from '@/api';
import ConfigDialog from '@/components/ConfigDialog.vue';
import FileSearchDialog from '@/components/FileSearchDialog.vue';
import HealthMenuItem from '@/components/HealthMenuItem.vue';
import IndexingStopsItem from '@/components/IndexingStopsItem.vue';
import NewTaskDialog from '@/components/NewTaskDialog.vue';
import QuickAddTasksDialog from '@/components/QuickAddTasksDialog.vue';
import TemplateMenuItem from '@/components/TemplateMenuItem.vue';
import { requestEventAlarms } from '@/event-alarms';
import { isTemplatePath } from '@/file-kinds';
import { canHaveChildNote } from '@/note-forest';
import { useFilesStore } from '@/stores/files';
import { useHealthStore } from '@/stores/health';
import { jwtDecode } from 'jwt-decode';

// Composables
const appStore = useAppStore();
const fileStore = useFilesStore();
const healthStore = useHealthStore();
const route = useRoute();
const router = useRouter();

// Reactive states
const notificationPermission = ref<'granted'| 'denied' | 'default'>('Notification' in window ? Notification.permission : 'denied');
const miniMainSidebar = ref(loadConfigValue("mini-main-sidebar", false));
const mobileDrawer = ref(false);
const loginUsername = ref("");
const loginPassword = ref("");
const templates = ref([] as string[]);
const uploadList = ref([] as UploadEntry[]);
const uploadMenuIsVisible = ref(false);
const newTaskDialogIsVisible = ref(false);
const quickAddDialogIsVisible = ref(false);
const configDialogIsVisible = ref(false);
const errors = ref([]);
const indexingStops = ref<IndexingStop[]>([]);

// Template Refs
const app = ref(null);
const fileInputEl = ref(null);
const routerViewEl = ref(null);

// Computed properties
const isDev = computed(() => {
    return import.meta.env.DEV;
});

// The path of the note being read, or `null` on any other screen. The route holds it as the
// segments of a repeatable parameter.
const openNotePath = computed((): string | null => {
    if (route.name !== 'Note') {
        return null;
    }
    const path = route.params.path;
    // `/note` alone has no path at all, which is neither a note nor a reason to offer one.
    return (Array.isArray(path) ? path.join('/') : path) || null;
});

// The open note when a new note can go under it, otherwise `null`. A note not saved yet has no
// file for the tree to nest a child under, and the tree has its own rule for which saved notes
// can have one.
const parentNotePath = computed((): string | null => {
    const path = openNotePath.value;
    if (path === null || route.query.mode === 'create' || !canHaveChildNote(path)) {
        return null;
    }
    return path;
});

const needRequestForNotificationPermission = computed(() => {
    return notificationPermission.value === "default";
});

const decodedToken = computed(() => {
    if (appStore.token) {
        return jwtDecode<Claim>(appStore.token);
    }
    else {
        return null;
    }
});

const username = computed(() => {
    if (decodedToken.value) {
        return decodedToken.value.sub;
    }
    else {
        return null;
    }
});

const email = computed((): string | null => {
    if (decodedToken.value) {
        return decodedToken.value.email;
    }
    else {
        return null;
    }
});

const uploadListBadgeColor = computed(() => {
    const [status, _] = uploadListStatus.value;

    if      (status === 'in-progress') { return 'blue';  }
    else if (status === 'error')       { return 'red';   }
    else if (status === 'success')     { return 'green'; }
    else {
        return 'gray';
    }
});

const uploadListBadgeIcon = computed(() => {
    const [status, _num] = uploadListStatus.value;

    if      (status === 'in-progress') { return mdiAutorenew;        }
    else if (status === 'error')       { return mdiExclamationThick; }
    else if (status === 'success')     { return mdiCheck;            }
    else {
        return mdiHelp;
    }
});

const uploadListStatus = computed(() => {
    let numInProgresses = 0;
    let numErrors = 0;
    let numSuccesses = 0;
    for (const e of uploadList.value) {
        if (e.status === 'in-progress') {
            numInProgresses += 1;
        }
        else if (e.status === 'error') {
            numErrors += 1;
        }
        else if (e.status === 'success') {
            numSuccesses += 1;
        }
    }

    if      (numInProgresses > 0)                      { return ['in-progress', numInProgresses]; }
    else if (numErrors > 0)                            { return ['error',       numErrors      ]; }
    else if (numSuccesses === uploadList.value.length) { return ['success',     numSuccesses   ]; }
    else {
        return ['unknown', -1];
    }
});

// Lifecycle hooks
onMounted(() => {
    loadCustomCss();

    (fileInputEl.value as HTMLInputElement).addEventListener('change', (e: any) => {
        if (e.target.files.length > 0) {
            // Start to upload the selected files
            uploadFiles(e.target.files);
            // Clear the selection
            e.target.value = '';
        }
    });

    // Function to determine if files are dragged or not
    function containsFiles(event: any) {
        if (event.dataTransfer.types) {
            for (const typ of event.dataTransfer.types) {
                if (typ == "Files") {
                    return true;
                }
            }
        }

        return false;
    }

    loadTemplates();
    refreshIndexingStops();
    refreshHealth();
    document.addEventListener('visibilitychange', onVisibilityChange);
    navigator.serviceWorker?.addEventListener('message', onWorkerMessage);

    // Handle drag and drop of files
    // TODO v-onで書き直す
    // TODO 参考: https://qiita.com/punkshiraishi/items/49b91767b5143bcb1fcc
    // TODO 参考: https://learnvue.co/articles/vue-drag-and-drop
    // TODO 参考: https://hackmd.io/@rhHzPg4WS26yfiXdOaOMTg/ryyQFR-K8
    const appEl = app.value.$el;
    appEl.addEventListener('dragenter', (e: any) => {
        if (containsFiles(e) && !appStore.draggingViewerContent) {
            // Show the drop area
            appEl.classList.add('drop-target');
        }
    });

    appEl.addEventListener('dragleave', (e: any) => {
        // Ignore if it's still inside appEl
        if (!e.currentTarget.contains(e.relatedTarget)) {
            if (containsFiles(e) && !appStore.draggingViewerContent) {
                // Hide the drop area
                appEl.classList.remove('drop-target');
            }
        }
    });

    appEl.addEventListener('dragover', (e: any) => {
        e.preventDefault();
    });

    appEl.addEventListener('drop', (e: any) => {
        if (containsFiles(e) && !appStore.draggingViewerContent) {
            // Start to upload the dropped files
            uploadFiles(e.dataTransfer.files);

            // Hide the drop area
            appEl.classList.remove('drop-target');

            e.preventDefault();
        }
    });
});

onUnmounted(() => {
    unloadCustomCss();
    document.removeEventListener('visibilitychange', onVisibilityChange);
    navigator.serviceWorker?.removeEventListener('message', onWorkerMessage);
});

// Methods
async function requestNotificationPermission() {
    if (!('Notification' in window)) { return; }

    const result = await Notification.requestPermission();
    notificationPermission.value = result;

    // Show an example notification if allowed
    if (result === "granted") {
        // First: Chrome on Android refuses `new Notification`, and an example that threw here used
        // to leave the phone unsubscribed until the next load.
        requestEventAlarms();
        const registration = await navigator.serviceWorker.ready;
        await registration.showNotification("Example notification from mory", {
            icon: import.meta.env.VITE_APP_APPLICATION_ROOT + 'favicon.png',
        });
    }
}

// A click on an event alarm, which the worker hands to a tab already open; see `notificationclick`
// in `public/service-worker.js`.
function onWorkerMessage(event: MessageEvent) {
    if (event.data?.type === 'open-note' && typeof event.data.path === 'string') {
        router.push({ name: 'Note', params: { path: event.data.path.split('/') } });
    }
}

function tokenExpired(callback: () => void) {
    appStore.invalidateToken(callback);
}

// A stop lasts until moried restarts, so noticing it the next time the app is looked at is soon
// enough. Polling would keep an idle tab talking to the server for a state that rarely changes.
async function refreshIndexingStops(): Promise<void> {
    if (!appStore.hasToken) {
        indexingStops.value = [];
        return;
    }
    try {
        const response = await fileStore.indexing();
        indexingStops.value = Array.isArray(response?.stopped) ? response.stopped : [];
    }
    catch {
        // A failed check says nothing about indexing, so keep showing what was last known.
    }
}

// The store checks again whenever this tab learns of a commit no tab has checked; this asks moried
// what HEAD is, for when nothing else would: loading the app, logging in, coming back to the tab.
function refreshHealth(): void {
    void healthStore.checkIfStale();
}

function onVisibilityChange() {
    if (document.visibilityState === 'visible') {
        refreshIndexingStops();
        refreshHealth();
    }
}

function loadTemplates() {
    fileStore.list()
        .then(entries => {
            templates.value = entries
                .map((entry: ListEntry2) => entry.path)
                .filter(isTemplatePath);
        }).catch(error => {
            if (error.response) {
                if (error.response.status === 401) {
                    // Unauthorized
                    tokenExpired(() => loadTemplates());
                }
                else {
                    throw error;
                }
            }
            else {
                throw error;
            }
        });
}

async function loadCustomCss() {
    try {
        // Try CSS file first
        const css = await fileStore.read('.mory/custom.css');
        // CSS file exists, use it directly
        const style = document.createElement('style');
        style.setAttribute('type', 'text/css');
        style.setAttribute('id', 'custom-css');
        style.innerText = css;
        document.head.appendChild(style);
    } catch (error) {
        if (error.response) {
            if (error.response.status === 401) {
                // Unauthorized
                tokenExpired(async () => await loadCustomCss());
                return;
            }
            else if (error.response.status === 404) {
                // CSS file not found, try LESS file
                await loadCustomLess();
                return;
            }
            else {
                throw error;
            }
        }
        else {
            throw error;
        }
    }
}

async function loadCustomLess() {
    try {
        // Start both operations in parallel
        const [source, { default: less }] = await Promise.all([
            fileStore.read('.mory/custom.less'),
            import('less'),
        ]);
        
        const output = await less.render(source, {
            globalVars: {
                'nav-height': '64px',
            },
        });
        
        const style = document.createElement('style');
        style.setAttribute('type', 'text/css');
        style.setAttribute('id', 'custom-css');
        style.innerText = output.css;
        document.head.appendChild(style);
    } catch (error) {
        if (error.response) {
            if (error.response.status === 401) {
                // Unauthorized
                tokenExpired(async () => await loadCustomCss());
            }
            else if (error.response.status === 404) {
                // We can simply ignore the error
            }
            else {
                throw error;
            }
        }
        else {
            throw error;
        }
    }
}

function unloadCustomCss() {
    for (const style of document.head.querySelectorAll('#custom-css')) {
        style.remove();
    }
}

function cleanUploadList() {
    uploadList.value = uploadList.value.filter(e => e.status === 'in-progress');
    uploadMenuIsVisible.value = false;
}

function uploadStatusColor(status: string) {
    if      (status === 'in-progress') { return 'blue';  }
    else if (status === 'error')       { return 'red';   }
    else if (status === 'success')     { return 'green'; }
    else {
        return 'gray';
    }
}

function uploadStatusIcon(status: string) {
    if      (status === 'in-progress') { return mdiAutorenew;        }
    else if (status === 'error')       { return mdiExclamationThick; }
    else if (status === 'success')     { return mdiCheck;            }
    else {
        return mdiHelp;
    }
}

// The drawer below `md` slides over the view, and would be left open behind the dialog.
function openNewTaskDialog() {
    mobileDrawer.value = false;
    newTaskDialogIsVisible.value = true;
}

function openQuickAddDialog() {
    mobileDrawer.value = false;
    quickAddDialogIsVisible.value = true;
}

function openConfigDialog(): void {
    mobileDrawer.value = false;
    configDialogIsVisible.value = true;
}

function focusConfigActivator(): void {
    // On a phone the drawer is closed, so return to the button that opens it.
    const activator = document.querySelector<HTMLElement>('.v-app-bar-nav-icon')
        ?? document.querySelector<HTMLElement>('.account-item');
    activator?.focus({ preventScroll: true });
}

function chooseFile() {
    (fileInputEl.value as HTMLInputElement).click();
    uploadMenuIsVisible.value = false;
}

function uploadFiles(files: File[]) {
    // Add the files to a FormData and uploadList
    const fd = new FormData();
    for (const file of files) {
        const uuid = crypto.randomUUID();

        fd.append(uuid, file);

        uploadList.value.push({
            uuid: uuid,
            filename: file.name,
            status: 'in-progress',
            statusMessage: 'Being uploaded...',
        });
    }

    // POST the FormData
    fileStore.upload(fd).then(results => {
        for (const [uuid, result, reason] of results) {
            const entry = uploadList.value.find(e => e.uuid === uuid);
            if (entry) {
                entry.status = result;
                // moried says why a file was refused and what to do instead, which is not the same
                // for every refusal: renaming the file mends a name already taken, but not a path
                // that names no file.
                entry.statusMessage = result === 'error'
                    ? reason ?? 'It was refused. Rename the file and upload it again.'
                    : 'Successfully uploaded';
            }
        }
    }).catch(error => {
        for (const uuid of fd.keys()) {
            const entry = uploadList.value.find(e => e.uuid === uuid);
            if (entry) {
                entry.status = 'error';
                entry.statusMessage = uploadFailure(error);
            }
        }
    });
}

// Why an upload failed whole. One too large is the likely case, and "status code 413" reads as a
// failure of the app rather than of the file: moried says how large an upload may be, and a proxy
// in front of it, which may hold to a smaller limit, answers with a page of its own.
function uploadFailure(error: unknown): string {
    if (axios.isAxiosError(error) && error.response?.status === 413) {
        const { data, headers } = error.response;
        const said = typeof data === 'string' && String(headers['content-type']).startsWith('text/plain')
            ? data
            : 'The upload is too large';
        return `${said}. Upload fewer files at once, or smaller ones.`;
    }
    return error instanceof Error ? error.message : String(error);
}

function copyToClipboard(text: string) {
    navigator.clipboard.writeText(text);
}

// Closed only once it is copied: this is the last there is of it.
async function copyLateAnswer(id: number, content: string): Promise<void> {
    await navigator.clipboard.writeText(content);
    appStore.letGoOfLateAnswer(id);
}

// The path to link the file by, once it is there under it: a refused upload's name is that of
// another file, which a note linking it would show instead. An upload goes to the repository's
// root, which a link reaches from a note in any directory only with a leading slash.
function copyUploadedPath(entry: UploadEntry) {
    if (entry.status === 'success') {
        copyToClipboard(`/${entry.filename}`);
    }
}

// Watchers
// Bookmarks to the former Config page open the dialog over Home. Consume the flag so closing it
// leaves an ordinary view address, and reopening the same bookmark opens it again.
watch(() => route.query.config, (requested) => {
    if (requested === '1') {
        openConfigDialog();
        const query = { ...route.query };
        delete query.config;
        void router.replace({ path: route.path, query, hash: route.hash });
    }
}, { immediate: true });

watch(miniMainSidebar, (newMiniMainSidebar: boolean) => {
  saveConfigValue("mini-main-sidebar", newMiniMainSidebar);
});

watch(() => appStore.hasToken, () => {
    refreshIndexingStops();
    refreshHealth();
});

// Never a check under the open settings: they edit a subscription by its place in the list the
// calendars store holds, and a check reads .mory/calendars.yaml into that store again, which could
// change the list, or empty it, under the edit. Closing them asks again.
watch(configDialogIsVisible, (visible) => {
    healthStore.hold(visible);
});

watch(() => route.name, () => {
    refreshIndexingStops();
});
</script>

<style scoped lang="scss">
#app {
    user-select: none;
    overflow: hidden;

    &.drop-target {
        &::after {
            content: '';
            display: block;
            pointer-events: none;

            position: absolute;
            top: 0;
            left: 0;
            width: 100%;
            height: 100%;
            z-index: 5;

            outline: 4px solid hsl(212, 100%, 50%);
            outline-offset: -4px;
            background-color: hsla(212, 100%, 50%, 0.33);
        }
    }
}

.app-bar-content {
    display: contents;
}

#nav {
    a {
        text-decoration: none;
    }
}

// A rail is one row wide between the insets, so the items in it are as wide as they are tall. The
// drawer's thin border eats into that width by an amount that depends on the screen's pixel ratio,
// so the inset that gives way to it is the far one: the near one stays put and the icons sit at
// the same place whether the drawer is a rail or open. Wider than a rail, the drawer keeps the
// inset of every other list.
.rail-drawer .v-list {
    padding-inline-start: var(--mory-list-inset);
    padding-inline-end: min(
        var(--mory-list-inset),
        calc(100% - (var(--mory-list-inset) + var(--mory-row-height)))
    );
}

// The line height `nav` gave titles, so a title and a subtitle fit the 32px every other item is.
.account-item :deep(.v-list-item-title) {
    line-height: 1.25rem;
}

// The logo and the nav icon share one box, so the swap changes nothing around them. It is the
// size of every other icon, to sit centred in the rail like them.
.logo-swap,
.drawer-logo {
    width: var(--mory-icon-size);
    height: var(--mory-icon-size);
}

.logo-swap {
    position: relative;

    &__logo {
        width: 100%;
    }

    &__logo,
    &__icon {
        transition: opacity 0.15s ease-in-out;
    }

    &__icon {
        position: absolute;
        top: 0;
        left: 0;
        opacity: 0;
    }
}

.drawer-header--rail {
    &:hover,
    &:focus-visible {
        .logo-swap__logo {
            opacity: 0;
        }

        .logo-swap__icon {
            opacity: 1;
        }
    }
}

.logo {
    display: inline-block;
    width: 48px;
    height: 48px;
    background-size: contain;
    background-position: center;
    background-repeat: no-repeat;
    background-image: url("/img/logo.svg");
}

.logo-text {
    font-weight: 300 !important;
    letter-spacing: 0.2em !important;
    overflow: visible;
}

.login-overlay {
    // The lock is the screen's illustration rather than an icon in a row, so it is drawn at the
    // size this screen wants it.
    .v-icon {
        font-size: 2rem;
    }

    position: fixed;
    top: 0;
    left: 0;
    width: 100%;
    height: 100%;
    z-index: 100;

    backdrop-filter: blur(16px);

    text-align: center;
    display: flex;
    flex-direction: column;

    &::before,
    &::after {
        content: '';
        flex: 1 1 0;
    }

    .form {
        width: calc(100% - 20px);
        max-width: 400px;
        margin: 0 auto;
        padding: 2em;

        display: flex;
        flex-direction: column;

        & > * {
            margin-top: 1em;
        }

        .field label {
            color: #000;
            text-shadow: 0 0 2px rgba(255, 255, 255, 0.5);
        }

        .field {
            text-align: left;
            display: flex;
            flex-direction: column;
            width: 20em;

            label {
                font-weight: bold;
            }
        }

        button {
            padding: 0.5em 1em;
        }
    }
}
</style>
