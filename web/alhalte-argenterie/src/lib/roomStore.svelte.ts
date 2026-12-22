import type { AlhalteApi } from './api';
import type { ExportLogOptions } from './roomExport';
import { createCharactersStore } from './stores/characters.svelte';
import { createChannelsStore } from './stores/channels.svelte';
import { createEphemeralsStore } from './stores/ephemerals.svelte';
import { createRoomSessionStore } from './stores/roomSession.svelte';
import { createScenesStore } from './stores/scenes.svelte';
import { createTabletopStore } from './stores/tabletop.svelte';

export type {
  CreateCharacterInput,
  CreateSceneOptions,
  CreateTabOptions,
  SendMessageOptions,
  SplitSceneTargetSpec,
  UpdateCharacterStatusInput,
  UpdateRoomAuthInput,
  UpdateTabSettingsInput,
} from './stores/types';
export type { ExportLogOptions };

/**
 * Composes the 6 domain sub-stores (`roomSession`, `scenes`, `characters`,
 * `tabletop`, `channels`, `ephemerals`) into a unified reactive Svelte 5 room store facade.
 */
export function createRoomStore(roomId: string, api: AlhalteApi) {
  let scenesStore!: ReturnType<typeof createScenesStore>;
  let charactersStore!: ReturnType<typeof createCharactersStore>;
  let tabletopStore!: ReturnType<typeof createTabletopStore>;
  let channelsStore!: ReturnType<typeof createChannelsStore>;
  let ephemeralsStore!: ReturnType<typeof createEphemeralsStore>;

  const session = createRoomSessionStore(roomId, api, {
    getActiveSceneId: () => scenesStore.activeSceneId,
    setActiveSceneId: (id) => {
      scenesStore.activeSceneId = id;
    },
    getActiveSceneTabletopAddr: () => scenesStore.activeScene?.tabletopStateAddr ?? '',
    getLobbyThumbnailTin: () =>
      scenesStore.lobbyScene?.bgi?.tin ?? scenesStore.lobbyScene?.bg?.tin,
    getSceneAssignedUserIds: () => scenesStore.scenes.flatMap((s) => s.userIds),
    onActiveTabletopUpdated: () => {
      scenesStore.applySceneMaterialYouIfNeeded(scenesStore.activeScene);
    },
    onChannelHeadEvent: (evt) => {
      channelsStore.handleChannelHeadEvent(evt);
    },
    onEphemeralEvent: (evt) => {
      ephemeralsStore.handleEphemeralEvent(evt);
    },
    onManifestsReloaded: async () => {
      await channelsStore.syncActiveTabOnManifestReload();
      scenesStore.applySceneMaterialYouIfNeeded(scenesStore.activeScene);
    },
    onResyncOtherChannels: () => channelsStore.resyncOtherChannels(),
    onDisposeSubStores: () => {
      tabletopStore.dispose();
      ephemeralsStore.dispose();
    },
  });

  ephemeralsStore = createEphemeralsStore({
    session,
    getActiveTabAddr: () => channelsStore.activeTabAddr,
  });

  channelsStore = createChannelsStore({
    session,
    getScenes: () => scenesStore.scenes,
    getActiveScene: () => scenesStore.activeScene,
    getSceneSwitching: () => scenesStore.sceneSwitching,
    getCharacters: () => charactersStore.characters,
    ensureSceneTabletopsLoaded: () => scenesStore.ensureSceneTabletopsLoaded(),
    ensureAllCharactersLoaded: () => charactersStore.ensureAllCharactersLoaded(),
    ensureCharacterLoaded: (charId, includeSecret) =>
      charactersStore.ensureCharacterLoaded(charId, includeSecret),
    onMessageAuthorObserved: (channelAddr, userId) => {
      ephemeralsStore.clearTypingForUser(channelAddr, userId);
    },
  });

  scenesStore = createScenesStore({
    session,
    buildTabRef: (manifestId, ch, isGlobal) => channelsStore.buildTabRef(manifestId, ch, isGlobal),
    getGlobalTabs: () => channelsStore.globalTabs,
    getTemplates: () => tabletopStore.templates,
    getCharacters: () => charactersStore.characters,
    getActiveTabAddr: () => channelsStore.activeTabAddr,
    setActiveTabAddr: (addr) => {
      channelsStore.activeTabAddr = addr;
    },
    catchupChannel: (addr) => channelsStore.catchupChannel(addr),
  });

  charactersStore = createCharactersStore({
    session,
    getScenes: () => scenesStore.scenes,
    getActiveScene: () => scenesStore.activeScene,
    ensureSceneTabletopsLoaded: (sceneIds) => scenesStore.ensureSceneTabletopsLoaded(sceneIds),
  });

  tabletopStore = createTabletopStore({
    session,
    getScenes: () => scenesStore.scenes,
    getActiveScene: () => scenesStore.activeScene,
    applySceneMaterialYouIfNeeded: (scene) => scenesStore.applySceneMaterialYouIfNeeded(scene),
  });

  return {
    // Session, auth & room metadata
    get roomId() {
      return session.roomId;
    },
    get loading() {
      return session.loading;
    },
    get sceneLoading() {
      return channelsStore.sceneLoading;
    },
    get error() {
      return session.error;
    },
    get currentUser() {
      return session.currentUser;
    },
    get currentUserId() {
      return session.currentUserId;
    },
    get canUseAssets() {
      return session.canUseAssets;
    },
    get manifests() {
      return session.manifests;
    },
    get rootManifest() {
      return session.rootManifest;
    },
    get roomName() {
      return session.roomName;
    },
    get activeJargonExtensions() {
      return session.activeJargonExtensions;
    },
    get canReadRoom() {
      return session.canReadRoom;
    },
    get canWriteRoom() {
      return session.canWriteRoom;
    },
    get isRoomOwner() {
      return session.isRoomOwner;
    },
    get effectiveRole() {
      return session.effectiveRole;
    },
    get rAuthTable() {
      return session.rAuthTable;
    },
    get postmaskTable() {
      return session.postmaskTable;
    },
    get userProfiles() {
      return session.userProfiles;
    },
    get roomMembers() {
      return session.roomMembers;
    },
    get roomMembersLoaded() {
      return session.roomMembersLoaded;
    },
    get roomMemberUserIds() {
      return session.roomMemberUserIds;
    },
    get activeRoomMemberUserIds() {
      return session.activeRoomMemberUserIds;
    },

    // Scenes
    get scenes() {
      return scenesStore.scenes;
    },
    get lobbyScene() {
      return scenesStore.lobbyScene;
    },
    get activeSceneId() {
      return scenesStore.activeSceneId;
    },
    get activeScene() {
      return scenesStore.activeScene;
    },
    get activeBgms() {
      return scenesStore.activeBgms;
    },
    get activeBgi() {
      return scenesStore.activeBgi;
    },
    get activeBg() {
      return scenesStore.activeBg;
    },
    get canWriteTabletop() {
      return scenesStore.canWriteTabletop;
    },
    get canCreateLocalTab() {
      return scenesStore.canCreateLocalTab;
    },
    get canCreateGlobalTab() {
      return scenesStore.canCreateGlobalTab;
    },
    get canSplitScene() {
      return scenesStore.canSplitScene;
    },

    // Tabletop & templates
    get templates() {
      return tabletopStore.templates;
    },

    // Characters
    get characters() {
      return charactersStore.characters;
    },
    get ownedCharacters() {
      return charactersStore.ownedCharacters;
    },

    // Channels & logs
    get globalTabs() {
      return channelsStore.globalTabs;
    },
    get activeTabAddr() {
      return channelsStore.activeTabAddr;
    },
    get activeTabMessages() {
      return channelsStore.activeTabMessages;
    },

    // Ephemerals
    get activeTabTypers() {
      return ephemeralsStore.activeTabTypers;
    },

    // Lifecycle & Lazy Load triggers
    initialize: session.initialize,
    dispose: session.dispose,
    resyncAfterResume: session.resyncAfterResume,
    reloadManifests: session.reloadManifests,
    refreshState: session.refreshState,
    ensureStatesLoaded: session.ensureStatesLoaded,
    ensureSceneTabletopsLoaded: scenesStore.ensureSceneTabletopsLoaded,
    ensureTemplatesLoaded: tabletopStore.ensureTemplatesLoaded,
    ensureAllCharactersLoaded: charactersStore.ensureAllCharactersLoaded,
    ensureCharacterLoaded: charactersStore.ensureCharacterLoaded,
    refreshRoomMembers: session.refreshRoomMembers,
    resolveUserProfiles: session.resolveUserProfiles,
    rememberUserProfile: session.rememberUserProfile,

    // Auth helpers
    canOwnManifest: session.canOwnManifest,
    canWriteState: session.canWriteState,
    canWriteEphemeral: session.canWriteEphemeral,
    isExplicitCharacterOwner: charactersStore.isExplicitCharacterOwner,
    canEditCharacter: charactersStore.canEditCharacter,
    canDeleteCharacter: charactersStore.canDeleteCharacter,

    // Channel actions
    catchupChannel: channelsStore.catchupChannel,
    setActiveTab: channelsStore.setActiveTab,
    sendMessage: channelsStore.sendMessage,
    editMessage: channelsStore.editMessage,
    deleteMessage: channelsStore.deleteMessage,
    createTab: channelsStore.createTab,
    updateTabSettings: channelsStore.updateTabSettings,
    exportLog: channelsStore.exportLog,

    // Ephemeral actions
    sendEphemeral: ephemeralsStore.sendEphemeral,
    notifyTyping: ephemeralsStore.notifyTyping,

    // Scene actions
    setActiveScene: scenesStore.setActiveScene,
    createScene: scenesStore.createScene,
    splitScenes: scenesStore.splitScenes,
    renameScene: scenesStore.renameScene,
    updateSceneAuth: scenesStore.updateSceneAuth,
    setBgi: scenesStore.setBgi,
    setBg: scenesStore.setBg,
    setBgm: scenesStore.setBgm,

    // Character actions
    createCharacter: charactersStore.createCharacter,
    updateCharacter: charactersStore.updateCharacter,
    importCcfoliaCharacter: charactersStore.importCcfoliaCharacter,
    updateCharacterStatus: charactersStore.updateCharacterStatus,
    deleteCharacter: charactersStore.deleteCharacter,
    transferCharacterOwnership: charactersStore.transferCharacterOwnership,

    // Room settings actions
    mutateState: session.mutateState,
    updateRoomAuth: session.updateRoomAuth,
    setUserRole: session.setUserRole,
    setRoomJargonExtensions: session.setRoomJargonExtensions,

    // Tabletop & template actions
    addPanel: tabletopStore.addPanel,
    updatePanelOrPiece: tabletopStore.updatePanelOrPiece,
    deletePanelOrPiece: tabletopStore.deletePanelOrPiece,
    placeCharacterPiece: tabletopStore.placeCharacterPiece,
    saveTabletopTemplate: tabletopStore.saveTabletopTemplate,
    overwriteTabletopTemplate: tabletopStore.overwriteTabletopTemplate,
    applyTabletopTemplate: tabletopStore.applyTabletopTemplate,
    deleteTabletopTemplate: tabletopStore.deleteTabletopTemplate,
    renameTabletopTemplate: tabletopStore.renameTabletopTemplate,
  };
}

export type RoomStore = ReturnType<typeof createRoomStore>;
