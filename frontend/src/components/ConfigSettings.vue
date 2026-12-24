<template>
    <div class="config-settings">
        <v-tabs
            v-model="selectedTab"
            direction="vertical"
            color="primary"
            class="config-tabs"
            aria-label="Settings groups"
            aria-orientation="vertical"
        >
            <template
                v-for="group of SETTINGS_GROUPS"
                v-bind:key="group.value"
            >
                <!-- The heading is drawn above the group's first tab but lives inside it, because
                     the slide group finds the selected tab to scroll into view by its index among
                     the tabs, and walks siblings for the arrow keys: an element of its own between
                     the tabs would put both off by one. A tablist may own only tabs anyway, so the
                     heading is hidden and describes each tab of its group instead. -->
                <v-tab
                    v-for="(tab, index) of group.tabs"
                    v-bind:id="`${tabsId}-tab-${tab.value}`"
                    v-bind:key="tab.value"
                    v-bind:value="tab.value"
                    v-bind:class="{ 'config-tab-first': index === 0 }"
                    v-bind:aria-controls="`${tabsId}-panel-${tab.value}`"
                    v-bind:aria-describedby="`${tabsId}-group-${group.value}`"
                >
                    <span
                        v-if="index === 0"
                        v-bind:id="`${tabsId}-group-${group.value}`"
                        class="config-tab-group text-label-small text-medium-emphasis"
                        aria-hidden="true"
                    >{{ group.label }}</span>
                    {{ tab.label }}
                </v-tab>
            </template>
        </v-tabs>
        <!-- Firefox puts a scrolling element in the tab order, so a panel taller than the
             dialog made Tab from its tab stop on this scroller first. The panel itself is
             focusable, and the keys that scroll it reach this element from there. -->
        <v-tabs-window
            v-model="selectedTab"
            v-bind:touch="false"
            class="config-panels"
            tabindex="-1"
        >
            <v-tabs-window-item
                value="general"
                v-bind="panelAttributes('general')"
            >
                <h2 class="text-title-medium mb-4">
                    General
                </h2>
                <StoredInBrowser
                    v-bind:busy="defaultConfigBusy"
                    v-bind:error="defaultConfigError"
                    v-on:load="loadDefault"
                    v-on:save="saveAsDefault"
                />
                <v-checkbox
                    v-model="currentLockScroll"
                    label="Lock Scroll by Default"
                />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="editor"
                v-bind="panelAttributes('editor')"
            >
                <h2 class="text-title-medium mb-4">
                    Editor
                </h2>
                <StoredInBrowser
                    v-bind:busy="defaultConfigBusy"
                    v-bind:error="defaultConfigError"
                    v-on:load="loadDefault"
                    v-on:save="saveAsDefault"
                />
                <v-checkbox
                    v-model="currentUseSimpleEditor"
                    label="Use Simple Editor"
                />
                <v-text-field
                    v-model="currentEditorFontFamily"
                    label="Font Family"
                />
                <v-slider
                    v-model="currentEditorFontSize"
                    label="Font Size"
                    min="1"
                    max="64"
                    step="0.5"
                    thumb-label
                >
                    <template #append>
                        <v-text-field
                            v-model="currentEditorFontSize"
                            type="text"
                            style="width: 6em"
                            suffix="pt"
                            readonly
                        />
                    </template>
                </v-slider>
                <v-slider
                    v-model="editorIndentSize"
                    label="Indent Size"
                    min="1"
                    max="16"
                    step="1"
                    thumb-label
                >
                    <template #append>
                        <v-text-field
                            v-model="editorIndentSize"
                            type="text"
                            suffix="spaces"
                            readonly
                        />
                    </template>
                </v-slider>
                <v-select
                    v-model="currentEditorTheme"
                    v-bind:items="editorThemes"
                    label="Theme"
                    item-title="name"
                    item-value="value"
                />
                <v-select
                    v-model="currentEditorKeybinding"
                    v-bind:items="editorKeybindings"
                    label="Keybinding"
                    item-title="name"
                    item-value="value"
                />
                <v-checkbox
                    v-model="editorEnableEmacsStyleBindings"
                    label="Enable Emacs-style bindings for non-Emacs key maps"
                    hide-details="auto"
                />
                <v-checkbox
                    v-model="editorVimInsertUnmapCtCd"
                    label="Unmap <C-t>/<C-d> in Vim insert mode"
                    hide-details="auto"
                />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="markdown"
                v-bind="panelAttributes('markdown')"
            >
                <h2 class="text-title-medium mb-4">
                    Markdown Rendering
                </h2>
                <StoredInBrowser
                    v-bind:busy="defaultConfigBusy"
                    v-bind:error="defaultConfigError"
                    v-on:load="loadDefault"
                    v-on:save="saveAsDefault"
                />
                <v-select
                    v-model="currentHighlightjsTheme"
                    v-bind:items="highlightjsThemes"
                    label="Code Block Syntax Highlight Theme"
                    item-title="name"
                    item-value="value"
                />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="navigation"
                v-bind="panelAttributes('navigation')"
            >
                <h2 class="text-title-medium mb-4">
                    Navigation Drawer
                </h2>
                <StoredInBrowser
                    v-bind:busy="defaultConfigBusy"
                    v-bind:error="defaultConfigError"
                    v-on:load="loadDefault"
                    v-on:save="saveAsDefault"
                />
                <p class="text-body-2 text-medium-emphasis mb-4">
                    The note tree shows the most recently changed notes and directories.
                    Pressing &ldquo;Show older&rdquo; reveals the next batch.
                </p>
                <v-slider
                    v-model="noteTreeInitialRows"
                    label="Initial Rows"
                    min="10"
                    max="100"
                    step="10"
                    thumb-label
                >
                    <template #append>
                        <v-text-field
                            v-model="noteTreeInitialRows"
                            type="text"
                            style="width: 7em"
                            suffix="rows"
                            readonly
                        />
                    </template>
                </v-slider>
                <v-slider
                    v-model="noteTreeRowIncrement"
                    label="Rows per Press"
                    min="10"
                    max="100"
                    step="10"
                    thumb-label
                >
                    <template #append>
                        <v-text-field
                            v-model="noteTreeRowIncrement"
                            type="text"
                            style="width: 7em"
                            suffix="rows"
                            readonly
                        />
                    </template>
                </v-slider>
            </v-tabs-window-item>
            <v-tabs-window-item
                value="tasks"
                v-bind="panelAttributes('tasks')"
            >
                <TasksSettings />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="task-assessment"
                v-bind="panelAttributes('task-assessment')"
            >
                <TaskAssessmentSettings />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="calendars"
                v-bind="panelAttributes('calendars')"
            >
                <CalendarsSettings />
            </v-tabs-window-item>
            <v-tabs-window-item
                value="ai-actions"
                v-bind="panelAttributes('ai-actions')"
            >
                <AiActionsSettings />
            </v-tabs-window-item>
        </v-tabs-window>
    </div>
</template>

<script lang="ts" setup>
import axios from 'axios';
import { ref, useId } from 'vue';

import AiActionsSettings from '@/components/AiActionsSettings.vue';
import CalendarsSettings from '@/components/CalendarsSettings.vue';
import StoredInBrowser from '@/components/StoredInBrowser.vue';
import TaskAssessmentSettings from '@/components/TaskAssessmentSettings.vue';
import TasksSettings from '@/components/TasksSettings.vue';
import { useFailureNotice } from '@/composables/failureNotice';
import { useFilesStore } from '@/stores/files';
import {
    DEFAULT_CONFIG_PATH,
    NOTE_TREE_INITIAL_ROWS,
    NOTE_TREE_ROW_INCREMENT,
    EDITOR_FONT_SIZE,
    useConfigValue,
} from '@/config';
import YAML from 'yaml';

// Composables
const files = useFilesStore();

// Grouped by where the settings are kept, which decides which browsers see them.
const SETTINGS_GROUPS = [
    {
        value: 'browser',
        label: 'This browser',
        tabs: [
            { value: 'general', label: 'General' },
            { value: 'editor', label: 'Editor' },
            { value: 'markdown', label: 'Markdown Rendering' },
            { value: 'navigation', label: 'Navigation Drawer' },
        ],
    },
    {
        value: 'repository',
        label: 'Repository',
        tabs: [
            { value: 'tasks', label: 'Tasks' },
            { value: 'task-assessment', label: 'Task Assessment' },
            { value: 'calendars', label: 'Calendars' },
            { value: 'ai-actions', label: 'AI Actions' },
        ],
    },
];
const tabsId = useId();

// Reactive states
const selectedTab = ref('general');
// Shared by the four panels that offer Load and Save, so a press on one shows on all of them and
// none can start a second commit while the first is under way.
const defaultConfigBusy = ref<'load' | 'save' | null>(null);
const defaultConfigError = ref('');
const { tellFailure } = useFailureNotice((message) => {
    defaultConfigError.value = message;
});
const editorThemes = ref([
    { name: 'Default (Light)',         value: 'default'                 },
    { name: 'One Dark',                value: 'one-dark'                },
]);
const editorKeybindings = ref([
    { name: 'Default',                                    value: 'default'      },
    { name: 'Emacs',                                      value: 'emacs'        },
    { name: 'Vim',                                        value: 'vim'          },
]);
const highlightjsThemes = ref([
    { name: 'A11y Dark',                            value: 'a11y-dark'                           },
    { name: 'A11y Light',                           value: 'a11y-light'                          },
    { name: 'Agate',                                value: 'agate'                               },
    { name: 'Androidstudio',                        value: 'androidstudio'                       },
    { name: 'An Old Hope',                          value: 'an-old-hope'                         },
    { name: 'Arduino Light',                        value: 'arduino-light'                       },
    { name: 'Arta',                                 value: 'arta'                                },
    { name: 'Ascetic',                              value: 'ascetic'                             },
    { name: 'Atom One Dark',                        value: 'atom-one-dark'                       },
    { name: 'Atom One Dark Reasonable',             value: 'atom-one-dark-reasonable'            },
    { name: 'Atom One Light',                       value: 'atom-one-light'                      },
    { name: 'Base16/3024',                          value: 'base16/3024'                         },
    { name: 'Base16/Apathy',                        value: 'base16/apathy'                       },
    { name: 'Base16/Apprentice',                    value: 'base16/apprentice'                   },
    { name: 'Base16/Ashes',                         value: 'base16/ashes'                        },
    { name: 'Base16/Atelier Cave Light',            value: 'base16/atelier-cave-light'           },
    { name: 'Base16/Atelier Cave',                  value: 'base16/atelier-cave'                 },
    { name: 'Base16/Atelier Dune Light',            value: 'base16/atelier-dune-light'           },
    { name: 'Base16/Atelier Dune',                  value: 'base16/atelier-dune'                 },
    { name: 'Base16/Atelier Estuary Light',         value: 'base16/atelier-estuary-light'        },
    { name: 'Base16/Atelier Estuary',               value: 'base16/atelier-estuary'              },
    { name: 'Base16/Atelier Forest Light',          value: 'base16/atelier-forest-light'         },
    { name: 'Base16/Atelier Forest',                value: 'base16/atelier-forest'               },
    { name: 'Base16/Atelier Heath Light',           value: 'base16/atelier-heath-light'          },
    { name: 'Base16/Atelier Heath',                 value: 'base16/atelier-heath'                },
    { name: 'Base16/Atelier Lakeside Light',        value: 'base16/atelier-lakeside-light'       },
    { name: 'Base16/Atelier Lakeside',              value: 'base16/atelier-lakeside'             },
    { name: 'Base16/Atelier Plateau Light',         value: 'base16/atelier-plateau-light'        },
    { name: 'Base16/Atelier Plateau',               value: 'base16/atelier-plateau'              },
    { name: 'Base16/Atelier Savanna Light',         value: 'base16/atelier-savanna-light'        },
    { name: 'Base16/Atelier Savanna',               value: 'base16/atelier-savanna'              },
    { name: 'Base16/Atelier Seaside Light',         value: 'base16/atelier-seaside-light'        },
    { name: 'Base16/Atelier Seaside',               value: 'base16/atelier-seaside'              },
    { name: 'Base16/Atelier Sulphurpool Light',     value: 'base16/atelier-sulphurpool-light'    },
    { name: 'Base16/Atelier Sulphurpool',           value: 'base16/atelier-sulphurpool'          },
    { name: 'Base16/Atlas',                         value: 'base16/atlas'                        },
    { name: 'Base16/Bespin',                        value: 'base16/bespin'                       },
    { name: 'Base16/Black Metal Bathory',           value: 'base16/black-metal-bathory'          },
    { name: 'Base16/Black Metal Burzum',            value: 'base16/black-metal-burzum'           },
    { name: 'Base16/Black Metal Dark Funeral',      value: 'base16/black-metal-dark-funeral'     },
    { name: 'Base16/Black Metal Gorgoroth',         value: 'base16/black-metal-gorgoroth'        },
    { name: 'Base16/Black Metal Immortal',          value: 'base16/black-metal-immortal'         },
    { name: 'Base16/Black Metal Khold',             value: 'base16/black-metal-khold'            },
    { name: 'Base16/Black Metal Marduk',            value: 'base16/black-metal-marduk'           },
    { name: 'Base16/Black Metal Mayhem',            value: 'base16/black-metal-mayhem'           },
    { name: 'Base16/Black Metal',                   value: 'base16/black-metal'                  },
    { name: 'Base16/Black Metal Nile',              value: 'base16/black-metal-nile'             },
    { name: 'Base16/Black Metal Venom',             value: 'base16/black-metal-venom'            },
    { name: 'Base16/Brewer',                        value: 'base16/brewer'                       },
    { name: 'Base16/Bright',                        value: 'base16/bright'                       },
    { name: 'Base16/Brogrammer',                    value: 'base16/brogrammer'                   },
    { name: 'Base16/Brush Trees Dark',              value: 'base16/brush-trees-dark'             },
    { name: 'Base16/Brush Trees',                   value: 'base16/brush-trees'                  },
    { name: 'Base16/Chalk',                         value: 'base16/chalk'                        },
    { name: 'Base16/Circus',                        value: 'base16/circus'                       },
    { name: 'Base16/Classic Dark',                  value: 'base16/classic-dark'                 },
    { name: 'Base16/Classic Light',                 value: 'base16/classic-light'                },
    { name: 'Base16/Codeschool',                    value: 'base16/codeschool'                   },
    { name: 'Base16/Colors',                        value: 'base16/colors'                       },
    { name: 'Base16/Cupcake',                       value: 'base16/cupcake'                      },
    { name: 'Base16/Cupertino',                     value: 'base16/cupertino'                    },
    { name: 'Base16/Danqing',                       value: 'base16/danqing'                      },
    { name: 'Base16/Darcula',                       value: 'base16/darcula'                      },
    { name: 'Base16/Darkmoss',                      value: 'base16/darkmoss'                     },
    { name: 'Base16/Darktooth',                     value: 'base16/darktooth'                    },
    { name: 'Base16/Dark Violet',                   value: 'base16/dark-violet'                  },
    { name: 'Base16/Decaf',                         value: 'base16/decaf'                        },
    { name: 'Base16/Default Dark',                  value: 'base16/default-dark'                 },
    { name: 'Base16/Default Light',                 value: 'base16/default-light'                },
    { name: 'Base16/Dirtysea',                      value: 'base16/dirtysea'                     },
    { name: 'Base16/Dracula',                       value: 'base16/dracula'                      },
    { name: 'Base16/Edge Dark',                     value: 'base16/edge-dark'                    },
    { name: 'Base16/Edge Light',                    value: 'base16/edge-light'                   },
    { name: 'Base16/Eighties',                      value: 'base16/eighties'                     },
    { name: 'Base16/Embers',                        value: 'base16/embers'                       },
    { name: 'Base16/Equilibrium Dark',              value: 'base16/equilibrium-dark'             },
    { name: 'Base16/Equilibrium Gray Dark',         value: 'base16/equilibrium-gray-dark'        },
    { name: 'Base16/Equilibrium Gray Light',        value: 'base16/equilibrium-gray-light'       },
    { name: 'Base16/Equilibrium Light',             value: 'base16/equilibrium-light'            },
    { name: 'Base16/Espresso',                      value: 'base16/espresso'                     },
    { name: 'Base16/Eva Dim',                       value: 'base16/eva-dim'                      },
    { name: 'Base16/Eva',                           value: 'base16/eva'                          },
    { name: 'Base16/Flat',                          value: 'base16/flat'                         },
    { name: 'Base16/Framer',                        value: 'base16/framer'                       },
    { name: 'Base16/Fruit Soda',                    value: 'base16/fruit-soda'                   },
    { name: 'Base16/Gigavolt',                      value: 'base16/gigavolt'                     },
    { name: 'Base16/Github',                        value: 'base16/github'                       },
    { name: 'Base16/Google Dark',                   value: 'base16/google-dark'                  },
    { name: 'Base16/Google Light',                  value: 'base16/google-light'                 },
    { name: 'Base16/Grayscale Dark',                value: 'base16/grayscale-dark'               },
    { name: 'Base16/Grayscale Light',               value: 'base16/grayscale-light'              },
    { name: 'Base16/Green Screen',                  value: 'base16/green-screen'                 },
    { name: 'Base16/Gruvbox Dark Hard',             value: 'base16/gruvbox-dark-hard'            },
    { name: 'Base16/Gruvbox Dark Medium',           value: 'base16/gruvbox-dark-medium'          },
    { name: 'Base16/Gruvbox Dark Pale',             value: 'base16/gruvbox-dark-pale'            },
    { name: 'Base16/Gruvbox Dark Soft',             value: 'base16/gruvbox-dark-soft'            },
    { name: 'Base16/Gruvbox Light Hard',            value: 'base16/gruvbox-light-hard'           },
    { name: 'Base16/Gruvbox Light Medium',          value: 'base16/gruvbox-light-medium'         },
    { name: 'Base16/Gruvbox Light Soft',            value: 'base16/gruvbox-light-soft'           },
    { name: 'Base16/Hardcore',                      value: 'base16/hardcore'                     },
    { name: 'Base16/Harmonic16 Dark',               value: 'base16/harmonic16-dark'              },
    { name: 'Base16/Harmonic16 Light',              value: 'base16/harmonic16-light'             },
    { name: 'Base16/Heetch Dark',                   value: 'base16/heetch-dark'                  },
    { name: 'Base16/Heetch Light',                  value: 'base16/heetch-light'                 },
    { name: 'Base16/Helios',                        value: 'base16/helios'                       },
    { name: 'Base16/Hopscotch',                     value: 'base16/hopscotch'                    },
    { name: 'Base16/Horizon Dark',                  value: 'base16/horizon-dark'                 },
    { name: 'Base16/Horizon Light',                 value: 'base16/horizon-light'                },
    { name: 'Base16/Humanoid Dark',                 value: 'base16/humanoid-dark'                },
    { name: 'Base16/Humanoid Light',                value: 'base16/humanoid-light'               },
    { name: 'Base16/Ia Dark',                       value: 'base16/ia-dark'                      },
    { name: 'Base16/Ia Light',                      value: 'base16/ia-light'                     },
    { name: 'Base16/Icy Dark',                      value: 'base16/icy-dark'                     },
    { name: 'Base16/Ir Black',                      value: 'base16/ir-black'                     },
    { name: 'Base16/Isotope',                       value: 'base16/isotope'                      },
    { name: 'Base16/Kimber',                        value: 'base16/kimber'                       },
    { name: 'Base16/London Tube',                   value: 'base16/london-tube'                  },
    { name: 'Base16/Macintosh',                     value: 'base16/macintosh'                    },
    { name: 'Base16/Marrakesh',                     value: 'base16/marrakesh'                    },
    { name: 'Base16/Material Darker',               value: 'base16/material-darker'              },
    { name: 'Base16/Material Lighter',              value: 'base16/material-lighter'             },
    { name: 'Base16/Material',                      value: 'base16/material'                     },
    { name: 'Base16/Material Palenight',            value: 'base16/material-palenight'           },
    { name: 'Base16/Material Vivid',                value: 'base16/material-vivid'               },
    { name: 'Base16/Materia',                       value: 'base16/materia'                      },
    { name: 'Base16/Mellow Purple',                 value: 'base16/mellow-purple'                },
    { name: 'Base16/Mexico Light',                  value: 'base16/mexico-light'                 },
    { name: 'Base16/Mocha',                         value: 'base16/mocha'                        },
    { name: 'Base16/Monokai',                       value: 'base16/monokai'                      },
    { name: 'Base16/Nebula',                        value: 'base16/nebula'                       },
    { name: 'Base16/Nord',                          value: 'base16/nord'                         },
    { name: 'Base16/Nova',                          value: 'base16/nova'                         },
    { name: 'Base16/Oceanicnext',                   value: 'base16/oceanicnext'                  },
    { name: 'Base16/Ocean',                         value: 'base16/ocean'                        },
    { name: 'Base16/Onedark',                       value: 'base16/onedark'                      },
    { name: 'Base16/One Light',                     value: 'base16/one-light'                    },
    { name: 'Base16/Outrun Dark',                   value: 'base16/outrun-dark'                  },
    { name: 'Base16/Papercolor Dark',               value: 'base16/papercolor-dark'              },
    { name: 'Base16/Papercolor Light',              value: 'base16/papercolor-light'             },
    { name: 'Base16/Paraiso',                       value: 'base16/paraiso'                      },
    { name: 'Base16/Pasque',                        value: 'base16/pasque'                       },
    { name: 'Base16/Phd',                           value: 'base16/phd'                          },
    { name: 'Base16/Pico',                          value: 'base16/pico'                         },
    { name: 'Base16/Pop',                           value: 'base16/pop'                          },
    { name: 'Base16/Porple',                        value: 'base16/porple'                       },
    { name: 'Base16/Qualia',                        value: 'base16/qualia'                       },
    { name: 'Base16/Railscasts',                    value: 'base16/railscasts'                   },
    { name: 'Base16/Rebecca',                       value: 'base16/rebecca'                      },
    { name: 'Base16/Ros Pine Dawn',                 value: 'base16/ros-pine-dawn'                },
    { name: 'Base16/Ros Pine',                      value: 'base16/ros-pine'                     },
    { name: 'Base16/Ros Pine Moon',                 value: 'base16/ros-pine-moon'                },
    { name: 'Base16/Sagelight',                     value: 'base16/sagelight'                    },
    { name: 'Base16/Sandcastle',                    value: 'base16/sandcastle'                   },
    { name: 'Base16/Seti Ui',                       value: 'base16/seti-ui'                      },
    { name: 'Base16/Shapeshifter',                  value: 'base16/shapeshifter'                 },
    { name: 'Base16/Silk Dark',                     value: 'base16/silk-dark'                    },
    { name: 'Base16/Silk Light',                    value: 'base16/silk-light'                   },
    { name: 'Base16/Snazzy',                        value: 'base16/snazzy'                       },
    { name: 'Base16/Solar Flare Light',             value: 'base16/solar-flare-light'            },
    { name: 'Base16/Solar Flare',                   value: 'base16/solar-flare'                  },
    { name: 'Base16/Solarized Dark',                value: 'base16/solarized-dark'               },
    { name: 'Base16/Solarized Light',               value: 'base16/solarized-light'              },
    { name: 'Base16/Spacemacs',                     value: 'base16/spacemacs'                    },
    { name: 'Base16/Summercamp',                    value: 'base16/summercamp'                   },
    { name: 'Base16/Summerfruit Dark',              value: 'base16/summerfruit-dark'             },
    { name: 'Base16/Summerfruit Light',             value: 'base16/summerfruit-light'            },
    { name: 'Base16/Synth Midnight Terminal Dark',  value: 'base16/synth-midnight-terminal-dark' },
    { name: 'Base16/Synth Midnight Terminal Light', value: 'base16/synth-midnight-terminal-light'},
    { name: 'Base16/Tango',                         value: 'base16/tango'                        },
    { name: 'Base16/Tender',                        value: 'base16/tender'                       },
    { name: 'Base16/Tomorrow',                      value: 'base16/tomorrow'                     },
    { name: 'Base16/Tomorrow Night',                value: 'base16/tomorrow-night'               },
    { name: 'Base16/Twilight',                      value: 'base16/twilight'                     },
    { name: 'Base16/Unikitty Dark',                 value: 'base16/unikitty-dark'                },
    { name: 'Base16/Unikitty Light',                value: 'base16/unikitty-light'               },
    { name: 'Base16/Vulcan',                        value: 'base16/vulcan'                       },
    { name: 'Base16/Windows 10 Light',              value: 'base16/windows-10-light'             },
    { name: 'Base16/Windows 10',                    value: 'base16/windows-10'                   },
    { name: 'Base16/Windows 95 Light',              value: 'base16/windows-95-light'             },
    { name: 'Base16/Windows 95',                    value: 'base16/windows-95'                   },
    { name: 'Base16/Windows High Contrast Light',   value: 'base16/windows-high-contrast-light'  },
    { name: 'Base16/Windows High Contrast',         value: 'base16/windows-high-contrast'        },
    { name: 'Base16/Windows Nt Light',              value: 'base16/windows-nt-light'             },
    { name: 'Base16/Windows Nt',                    value: 'base16/windows-nt'                   },
    { name: 'Base16/Woodland',                      value: 'base16/woodland'                     },
    { name: 'Base16/Xcode Dusk',                    value: 'base16/xcode-dusk'                   },
    { name: 'Base16/Zenburn',                       value: 'base16/zenburn'                      },
    { name: 'Brown Paper',                          value: 'brown-paper'                         },
    { name: 'Codepen Embed',                        value: 'codepen-embed'                       },
    { name: 'Color Brewer',                         value: 'color-brewer'                        },
    { name: 'Dark',                                 value: 'dark'                                },
    { name: 'Default',                              value: 'default'                             },
    { name: 'Devibeans',                            value: 'devibeans'                           },
    { name: 'Docco',                                value: 'docco'                               },
    { name: 'Far',                                  value: 'far'                                 },
    { name: 'Felipec',                              value: 'felipec'                             },
    { name: 'Foundation',                           value: 'foundation'                          },
    { name: 'Github Dark Dimmed',                   value: 'github-dark-dimmed'                  },
    { name: 'Github Dark',                          value: 'github-dark'                         },
    { name: 'Github',                               value: 'github'                              },
    { name: 'Gml',                                  value: 'gml'                                 },
    { name: 'Googlecode',                           value: 'googlecode'                          },
    { name: 'Gradient Dark',                        value: 'gradient-dark'                       },
    { name: 'Gradient Light',                       value: 'gradient-light'                      },
    { name: 'Grayscale',                            value: 'grayscale'                           },
    { name: 'Hybrid',                               value: 'hybrid'                              },
    { name: 'Idea',                                 value: 'idea'                                },
    { name: 'Intellij Light',                       value: 'intellij-light'                      },
    { name: 'Ir Black',                             value: 'ir-black'                            },
    { name: 'Isbl Editor Dark',                     value: 'isbl-editor-dark'                    },
    { name: 'Isbl Editor Light',                    value: 'isbl-editor-light'                   },
    { name: 'Kimbie Dark',                          value: 'kimbie-dark'                         },
    { name: 'Kimbie Light',                         value: 'kimbie-light'                        },
    { name: 'Lightfair',                            value: 'lightfair'                           },
    { name: 'Lioshi',                               value: 'lioshi'                              },
    { name: 'Magula',                               value: 'magula'                              },
    { name: 'Mono Blue',                            value: 'mono-blue'                           },
    { name: 'Monokai',                              value: 'monokai'                             },
    { name: 'Monokai Sublime',                      value: 'monokai-sublime'                     },
    { name: 'Night Owl',                            value: 'night-owl'                           },
    { name: 'Nnfx Dark',                            value: 'nnfx-dark'                           },
    { name: 'Nnfx Light',                           value: 'nnfx-light'                          },
    { name: 'Nord',                                 value: 'nord'                                },
    { name: 'Obsidian',                             value: 'obsidian'                            },
    { name: 'Panda Syntax Dark',                    value: 'panda-syntax-dark'                   },
    { name: 'Panda Syntax Light',                   value: 'panda-syntax-light'                  },
    { name: 'Paraiso Dark',                         value: 'paraiso-dark'                        },
    { name: 'Paraiso Light',                        value: 'paraiso-light'                       },
    { name: 'Pojoaque',                             value: 'pojoaque'                            },
    { name: 'Purebasic',                            value: 'purebasic'                           },
    { name: 'Qtcreator Dark',                       value: 'qtcreator-dark'                      },
    { name: 'Qtcreator Light',                      value: 'qtcreator-light'                     },
    { name: 'Rainbow',                              value: 'rainbow'                             },
    { name: 'Routeros',                             value: 'routeros'                            },
    { name: 'School Book',                          value: 'school-book'                         },
    { name: 'Shades of Purple',                     value: 'shades-of-purple'                    },
    { name: 'Srcery',                               value: 'srcery'                              },
    { name: 'Stackoverflow Dark',                   value: 'stackoverflow-dark'                  },
    { name: 'Stackoverflow Light',                  value: 'stackoverflow-light'                 },
    { name: 'Sunburst',                             value: 'sunburst'                            },
    { name: 'Tokyo Night Dark',                     value: 'tokyo-night-dark'                    },
    { name: 'Tokyo Night Light',                    value: 'tokyo-night-light'                   },
    { name: 'Tomorrow Night Blue',                  value: 'tomorrow-night-blue'                 },
    { name: 'Tomorrow Night Bright',                value: 'tomorrow-night-bright'               },
    { name: 'Vs2015',                               value: 'vs2015'                              },
    { name: 'Vs',                                   value: 'vs'                                  },
    { name: 'Xcode',                                value: 'xcode'                               },
    { name: 'Xt256',                                value: 'xt256'                               },
]);
const currentUseSimpleEditor = useConfigValue('use-simple-editor', false);
const currentLockScroll = useConfigValue('lock-scroll', false);
const currentEditorFontFamily = useConfigValue('editor-font-family', 'Menlo, monospace');
const currentEditorFontSize = useConfigValue('editor-font-size', EDITOR_FONT_SIZE);
const editorIndentSize = useConfigValue('editor-indent-size', 2);
const noteTreeInitialRows = useConfigValue('note-tree-initial-rows', NOTE_TREE_INITIAL_ROWS);
const noteTreeRowIncrement = useConfigValue('note-tree-row-increment', NOTE_TREE_ROW_INCREMENT);
const currentEditorTheme = useConfigValue('editor-theme', 'default');
const currentEditorKeybinding = useConfigValue('editor-keybinding', 'default');
const editorEnableEmacsStyleBindings = useConfigValue('editor-enable-emacs-style-bindings', false);
const editorVimInsertUnmapCtCd = useConfigValue('editor-vim-insert-unmap-ct-cd', false);
const currentHighlightjsTheme = useConfigValue('highlightjs-theme', 'default');

// Every browser setting under its name in DEFAULT_CONFIG_PATH. Saving and loading both walk this
// one list, so a setting added here is in both, and one left out is in neither.
const DEFAULT_CONFIG_FIELDS: Record<string, { value: unknown }> = {
    useSimpleEditor: currentUseSimpleEditor,
    lockScroll: currentLockScroll,
    editorFontFamily: currentEditorFontFamily,
    editorFontSize: currentEditorFontSize,
    editorIndentSize,
    editorTheme: currentEditorTheme,
    editorKeybinding: currentEditorKeybinding,
    editorEnableEmacsStyleBindings,
    editorVimInsertUnmapCtCd,
    highlightjsTheme: currentHighlightjsTheme,
    noteTreeInitialRows,
    noteTreeRowIncrement,
};

// Methods
function panelAttributes(value: string) {
    return {
        id: `${tabsId}-panel-${value}`,
        role: 'tabpanel',
        'aria-labelledby': `${tabsId}-tab-${value}`,
        tabindex: 0,
    };
}

async function loadDefault() {
    defaultConfigBusy.value = 'load';
    defaultConfigError.value = '';
    try {
        const config = YAML.parse(await files.read(DEFAULT_CONFIG_PATH));
        for (const [name, setting] of Object.entries(DEFAULT_CONFIG_FIELDS)) {
            const value = config?.[name];
            // A file saved before a setting existed lacks it, and that setting keeps the value it
            // has here: assigning undefined would store the string "undefined", which
            // loadConfigValue throws on at the next start.
            if (value !== undefined) {
                setting.value = value;
            }
        }
    }
    catch (err) {
        defaultConfigError.value = axios.isAxiosError(err) && err.response?.status === 404
            ? `The repository has no ${DEFAULT_CONFIG_PATH} yet. Save to repository writes one.`
            : `Could not load ${DEFAULT_CONFIG_PATH}: ${err}`;
    }
    finally {
        defaultConfigBusy.value = null;
    }
}

async function saveAsDefault() {
    const config = Object.fromEntries(
        Object.entries(DEFAULT_CONFIG_FIELDS).map(([name, setting]) => [name, setting.value]),
    );
    defaultConfigBusy.value = 'save';
    defaultConfigError.value = '';
    try {
        await files.write(DEFAULT_CONFIG_PATH, YAML.stringify(config));
    }
    catch (err) {
        tellFailure(`Could not save ${DEFAULT_CONFIG_PATH}: ${err}`);
    }
    finally {
        defaultConfigBusy.value = null;
    }
}

</script>

<style scoped lang="scss">
.config-settings {
    display: flex;
    gap: 24px;
    padding: 16px 24px 24px;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
}

.config-tabs {
    flex: 0 0 200px;

    :deep(.v-tab) {
        justify-content: flex-start;
    }

    :deep(.v-btn__content) {
        white-space: normal;
        text-align: left;
    }
}

// The heading is drawn in the margin above its tab, outside the tab's box, so that hovering or
// selecting the tab does not shade it; the button clips its content unless told otherwise.
.config-tab-first {
    overflow: visible;
    margin-top: 32px;

    &:not(:first-child) {
        margin-top: 48px;
    }
}

.config-tab-group {
    position: absolute;
    right: 0;
    bottom: 100%;
    left: 0;
    padding: 8px 16px;
    // A press on the heading is not a press on the tab it belongs to.
    pointer-events: none;
}

.config-panels {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 8px;
}

@media (max-width: 599px) {
    .config-settings {
        gap: 12px;
        padding: 12px;
    }

    .config-panels {
        :deep(.v-slider.v-input--horizontal) {
            grid-template-areas: "prepend prepend" "control append" "messages messages";
            grid-template-columns: minmax(0, 1fr) max-content;
            grid-template-rows: auto auto auto;
        }

        :deep(.v-slider > .v-input__prepend) {
            margin-inline-end: 0;
        }
    }

    .config-tabs {
        flex-basis: 112px;

        :deep(.v-tab) {
            min-width: 0;
            padding-inline: 8px;
        }
    }

    .config-tab-group {
        padding-inline: 8px;
    }
}
</style>
