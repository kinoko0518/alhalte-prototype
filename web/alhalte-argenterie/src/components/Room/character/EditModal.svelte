<script lang="ts" module>
  import type { CreateCharacterInput } from "../../../lib/roomStore.svelte";

  export interface CharacterEditSavePayload {
    mode: "create" | "edit";
    characterId?: string;
    input: CreateCharacterInput;
  }
</script>

<script lang="ts">
  import {
    Button,
    Dialog,
    Divider,
    LinearProgress,
  } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import type { AlhalteApi } from "../../../lib/api";
  import { convertCcfoliaCharacter } from "../../../lib/orfevre";
  import { resolveAssetUrl } from "../../../lib/resolvers";
  import { BINDING_CHARACTER_STATUS } from "../../../lib/roomAuth";
  import type { RoomStore } from "../../../lib/roomStore.svelte";
  import type {
    CharacterEmotionEntry,
    CharacterParameterEntry,
    CharacterStatusEntry,
    CharacterView,
  } from "../../../lib/types";
  import AssetPickerModal from "../AssetPickerModal.svelte";
  import CharacterAccessSection from "./AccessSection.svelte";
  import CharacterPaletteSection, {
    type EditableEmotionRow,
  } from "./PaletteSection.svelte";
  import CharacterProfileSection from "./ProfileSection.svelte";
  import CharacterStatusSection, {
    type EditableParamRow,
    type EditableStatusRow,
  } from "./StatusSection.svelte";

  interface Props {
    open?: boolean;
    store?: RoomStore;
    api: AlhalteApi;
    character?: CharacterView | null;
    onSave?: (payload: CharacterEditSavePayload) => void | Promise<void>;
    onDelete?: (character: CharacterView) => void | Promise<void>;
    onCancel?: () => void;
  }

  const trimStr = (v: unknown): string => String(v ?? "").trim();

  let {
    open = $bindable(false),
    store,
    api,
    character = null,
    onSave,
    onDelete,
    onCancel,
  }: Props = $props();

  let rowSeq = 1;
  let busy = $state(false);
  let errorMessage = $state<string | null>(null);
  let deleteConfirmOpen = $state(false);
  let transferMenuOpen = $state(false);
  let transferAnchorEl = $state<HTMLElement | undefined>(undefined);

  // Profile & secret fields
  let name = $state("");
  let picture = $state("");
  let icon = $state("");
  let hideStatus = $state(false);
  let initiativeInput = $state<string | number | null>("");
  let memo = $state("");
  let refUrl = $state("");
  let chatPaletteText = $state("");
  let statusRows = $state<EditableStatusRow[]>([]);
  let paramRows = $state<EditableParamRow[]>([]);
  let emotionRows = $state<EditableEmotionRow[]>([]);

  // CCFOLIA import UI state
  let showCcfoliaPaste = $state(false);
  let ccfoliaJsonText = $state("");
  let ccfoliaStatus = $state<string | null>(null);

  // AssetPicker target state
  let assetPickerOpen = $state(false);
  let assetPickerTarget = $state<
    | { kind: "picture" }
    | { kind: "icon" }
    | { kind: "emotion"; rowId: number }
    | null
  >(null);

  const isEditMode = $derived(Boolean(character));
  const canUseAssets = $derived(store ? store.canUseAssets : true);
  const canManageOwnership = $derived(
    Boolean(isEditMode && character && (!store || store.canDeleteCharacter(character))),
  );
  const pictureUrl = $derived(resolveAssetUrl(picture, api));

  function populateFromCharacter(ch: CharacterView | null): void {
    errorMessage = null;
    deleteConfirmOpen = false;
    ccfoliaStatus = null;
    showCcfoliaPaste = false;
    ccfoliaJsonText = "";

    if (!ch) {
      name = "";
      picture = "";
      icon = "";
      hideStatus = false;
      initiativeInput = "";
      memo = "";
      refUrl = "";
      chatPaletteText = "";
      statusRows = [
        { id: rowSeq++, label: "HP", value: "10", max: "10" },
        { id: rowSeq++, label: "MP", value: "10", max: "10" },
      ];
      paramRows = [];
      emotionRows = [];
      return;
    }

    name = ch.name;
    picture = ch.picture ?? "";
    icon = ch.icon ?? "";

    const manifest = store?.manifests.find(
      (m) => m.manifestId === ch.manifestId,
    );
    const statusEntry = manifest?.states.find(
      (s) => s.binding === BINDING_CHARACTER_STATUS,
    );
    hideStatus = statusEntry
      ? statusEntry.auth.default === 0
      : !ch.canReadStatus;

    initiativeInput = ch.initiative !== null ? String(ch.initiative) : "";
    memo = ch.memo ?? "";
    refUrl = ch.refUrl ?? "";
    chatPaletteText = (ch.chatPalette ?? []).join("\n");
    statusRows = ch.statuses.map((st) => ({
      id: rowSeq++,
      label: st.label,
      value: String(st.value),
      max: st.max !== undefined ? String(st.max) : "",
    }));
    paramRows = ch.parameters.map((pr) => ({
      id: rowSeq++,
      label: pr.label,
      value: String(pr.value),
    }));
    emotionRows = ch.emotions.map((em) => ({
      id: rowSeq++,
      label: em.label,
      icon: em.icon ?? "",
    }));
  }

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      populateFromCharacter(character);
    }
    wasOpen = open;
  });

  async function applyCcfoliaJson(rawJson: string): Promise<void> {
    errorMessage = null;
    ccfoliaStatus = null;
    const trimmed = rawJson.trim();
    if (!trimmed) {
      errorMessage = "ccfolia の JSON が空です";
      return;
    }

    try {
      const converted = await convertCcfoliaCharacter(trimmed);
      name = converted.name;
      hideStatus = converted.hide_status;
      if (converted.icon_url) icon = converted.icon_url;
      memo = converted.memo;
      refUrl = converted.external_url;
      chatPaletteText = converted.chat_palette.join("\n");
      emotionRows = converted.faces.map((f) => ({
        id: rowSeq++,
        label: f.label,
        icon: f.icon_url,
      }));
      initiativeInput = String(converted.initiative);
      statusRows = converted.statuses.map((s) => ({
        id: rowSeq++,
        label: s.label,
        value: s.value,
        max: s.max ?? "",
      }));
      paramRows = converted.params.map((p) => ({
        id: rowSeq++,
        label: p.label,
        value: p.value,
      }));

      showCcfoliaPaste = false;
      ccfoliaStatus = `「${converted.name}」のデータを取り込みました`;
    } catch (err) {
      errorMessage =
        err instanceof Error
          ? err.message
          : "ccfolia 駒 JSON の解析に失敗しました";
    }
  }

  async function handleImportFromClipboard(): Promise<void> {
    errorMessage = null;
    if (typeof navigator !== "undefined" && navigator.clipboard?.readText) {
      try {
        const text = await navigator.clipboard.readText();
        if (text && text.trim().startsWith("{")) {
          ccfoliaJsonText = text;
          await applyCcfoliaJson(text);
          return;
        }
      } catch {
        // Clipboard permission denied or unavailable; fall back to paste box
      }
    }
    showCcfoliaPaste = !showCcfoliaPaste;
  }

  function addStatusRow(): void {
    statusRows = [
      ...statusRows,
      { id: rowSeq++, label: "", value: "0", max: "" },
    ];
  }

  function removeStatusRow(id: number): void {
    statusRows = statusRows.filter((r) => r.id !== id);
  }

  function addParamRow(): void {
    paramRows = [...paramRows, { id: rowSeq++, label: "", value: "" }];
  }

  function removeParamRow(id: number): void {
    paramRows = paramRows.filter((r) => r.id !== id);
  }

  function addEmotionRow(): void {
    emotionRows = [...emotionRows, { id: rowSeq++, label: "", icon: "" }];
  }

  function removeEmotionRow(id: number): void {
    emotionRows = emotionRows.filter((r) => r.id !== id);
  }

  function openAssetPicker(
    target:
      | { kind: "picture" }
      | { kind: "icon" }
      | { kind: "emotion"; rowId: number },
  ): void {
    assetPickerTarget = target;
    assetPickerOpen = true;
  }

  function handleAssetSelect(tinId: string): void {
    if (!assetPickerTarget) return;
    if (assetPickerTarget.kind === "picture") {
      picture = tinId;
    } else if (assetPickerTarget.kind === "icon") {
      icon = tinId;
    } else if (assetPickerTarget.kind === "emotion") {
      const targetRowId = assetPickerTarget.rowId;
      emotionRows = emotionRows.map((row) =>
        row.id === targetRowId ? { ...row, icon: tinId } : row,
      );
    }
    assetPickerOpen = false;
  }

  function parseInputPayload(): CreateCharacterInput {
    const cleanName = trimStr(name);
    const initTrim = trimStr(initiativeInput);
    const parsedInitiative = initTrim === "" ? null : Number(initTrim);

    const statuses: CharacterStatusEntry[] = statusRows
      .filter((r) => trimStr(r.label).length > 0)
      .map((r) => {
        const valTrim = trimStr(r.value);
        const val = Number(valTrim || "0");
        const maxTrim = trimStr(r.max);
        const maxVal = maxTrim === "" ? undefined : Number(maxTrim);
        return {
          label: trimStr(r.label),
          value: Number.isFinite(val) ? val : 0,
          ...(maxVal !== undefined && Number.isFinite(maxVal)
            ? { max: maxVal }
            : {}),
        };
      });

    const parameters: CharacterParameterEntry[] = paramRows
      .filter((r) => trimStr(r.label).length > 0)
      .map((r) => {
        const raw = trimStr(r.value);
        let typedVal: string | number | boolean = raw;
        if (raw === "true") typedVal = true;
        else if (raw === "false") typedVal = false;
        else if (/^-?\d+(\.\d+)?$/.test(raw)) {
          const num = Number(raw);
          if (Number.isFinite(num)) typedVal = num;
        }
        return {
          label: trimStr(r.label),
          value: typedVal,
        };
      });

    const emotions: CharacterEmotionEntry[] = emotionRows
      .filter((r) => trimStr(r.label).length > 0)
      .map((r) => {
        const iconTrim = trimStr(r.icon);
        return {
          label: trimStr(r.label),
          ...(iconTrim ? { icon: iconTrim } : {}),
        };
      });

    const chatPalette = String(chatPaletteText ?? "")
      .split(/\r?\n/)
      .map((line) => line.trimEnd())
      .filter((line) => line.length > 0);

    const pictureTrim = trimStr(picture);
    const iconTrim = trimStr(icon);

    return {
      name: cleanName,
      ...(pictureTrim ? { picture: pictureTrim } : {}),
      ...(iconTrim ? { icon: iconTrim } : {}),
      initiative:
        parsedInitiative !== null && Number.isFinite(parsedInitiative)
          ? parsedInitiative
          : null,
      hideStatus,
      memo: String(memo ?? ""),
      refUrl: trimStr(refUrl),
      chatPalette,
      statuses,
      parameters,
      emotions,
    };
  }

  async function handleSave(): Promise<void> {
    if (!name.trim()) {
      errorMessage = "キャラクター名を入力してください";
      return;
    }
    busy = true;
    errorMessage = null;
    try {
      const input = parseInputPayload();
      let charId = character?.manifestId;
      if (store) {
        if (character) {
          await store.updateCharacter(character, input);
        } else {
          charId = await store.createCharacter(input);
        }
      }
      await onSave?.({
        mode: character ? "edit" : "create",
        characterId: charId,
        input,
      });
      open = false;
    } catch (err) {
      errorMessage =
        err instanceof Error ? err.message : "キャラクターの保存に失敗しました";
    } finally {
      busy = false;
    }
  }

  function handleCancel(): void {
    open = false;
    onCancel?.();
  }

  async function handleConfirmDelete(): Promise<void> {
    if (!character) return;
    busy = true;
    errorMessage = null;
    try {
      if (onDelete) {
        await onDelete(character);
      } else if (store) {
        await store.deleteCharacter(character.manifestId);
      }
      deleteConfirmOpen = false;
      open = false;
      onCancel?.();
    } catch (err) {
      deleteConfirmOpen = false;
      errorMessage =
        err instanceof Error ? err.message : "キャラクターの削除に失敗しました";
    } finally {
      busy = false;
    }
  }
</script>

<Dialog
  bind:open
  headline={isEditMode ? "キャラクター編集" : "キャラクター作成"}
  divider
  class="character-edit-dialog"
  onclose={() => onCancel?.()}
>
  <div class="char-edit-body">
    {#if busy}
      <LinearProgress indeterminate />
    {/if}

    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}

    <CharacterProfileSection
      {api}
      {busy}
      {canUseAssets}
      {isEditMode}
      {canManageOwnership}
      bind:name
      bind:picture
      bind:icon
      bind:refUrl
      bind:hideStatus
      bind:initiativeInput
      bind:memo
      {ccfoliaStatus}
      bind:showCcfoliaPaste
      bind:ccfoliaJsonText
      onPickPicture={() => openAssetPicker({ kind: "picture" })}
      onPickIcon={() => openAssetPicker({ kind: "icon" })}
      onImportClipboard={handleImportFromClipboard}
      onApplyCcfoliaJson={applyCcfoliaJson}
    />

    <Divider />

    <section class="form-section">
      <CharacterStatusSection
        {busy}
        bind:statusRows
        bind:paramRows
        onAddStatusRow={addStatusRow}
        onRemoveStatusRow={removeStatusRow}
        onAddParamRow={addParamRow}
        onRemoveParamRow={removeParamRow}
      />

      <CharacterPaletteSection
        {api}
        {busy}
        {canUseAssets}
        bind:emotionRows
        bind:chatPaletteText
        onAddEmotionRow={addEmotionRow}
        onRemoveEmotionRow={removeEmotionRow}
        onPickEmotionAsset={(rowId) => openAssetPicker({ kind: "emotion", rowId })}
      />
    </section>
  </div>

  {#snippet actions()}
    {#if canManageOwnership && character}
      <div class="char-owner-actions">
        <Button
          type="button"
          variant="tonal"
          shape="round"
          class="char-delete-pill-btn"
          disabled={busy}
          onclick={() => (deleteConfirmOpen = true)}
        >
          {#snippet start()}<Icon>delete</Icon>{/snippet}
          削除
        </Button>
        {#if store}
          <Button
            type="button"
            variant="tonal"
            shape="round"
            bind:element={transferAnchorEl}
            disabled={busy}
            onclick={() => (transferMenuOpen = !transferMenuOpen)}
          >
            {#snippet start()}<Icon>swap_horiz</Icon>{/snippet}
            移管
          </Button>
        {/if}
      </div>
    {/if}
    <Button
      type="button"
      variant="outlined"
      disabled={busy}
      onclick={handleCancel}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={busy || !name.trim()}
      onclick={handleSave}
    >
      保存
    </Button>
  {/snippet}

  {#if canManageOwnership && character}
    <CharacterAccessSection
      {store}
      {api}
      {character}
      {busy}
      bind:deleteConfirmOpen
      bind:transferMenuOpen
      bind:transferAnchorEl
      onConfirmDelete={handleConfirmDelete}
      onTransferred={(_targetName, targetUid) => {
        if (
          store &&
          !store.isRoomOwner &&
          store.currentUserId &&
          store.currentUserId.toLowerCase() !== targetUid.toLowerCase()
        ) {
          open = false;
          onCancel?.();
        }
      }}
      onError={(msg) => {
        errorMessage = msg;
      }}
    />
  {/if}
</Dialog>

<AssetPickerModal
  bind:open={assetPickerOpen}
  {api}
  accept="image/*"
  filterKind="image"
  onSelect={(tinId) => handleAssetSelect(tinId)}
/>

<style>
  :global(.character-edit-dialog) {
    --np-dialog-container-width: 48rem;
  }

  :global(.character-edit-dialog .np-dialog-scroller) {
    overflow-x: hidden;
  }

  .char-owner-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-inline-end: auto;
  }

  :global(.char-delete-pill-btn) {
    --np-tonal-button-container-color: var(--np-color-error-container);
    --np-tonal-button-label-text-color: var(--np-color-on-error-container);
    --np-button-container-color: var(--np-color-error-container);
    --np-button-label-text-color: var(--np-color-on-error-container);
  }

  :global(.char-delete-dialog-icon) {
    color: var(--np-color-error);
  }

  .char-edit-body {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding: 0.625rem 0.625rem 0.5rem 0;
    min-width: 0;
    max-width: 100%;
    box-sizing: border-box;
  }

  .char-edit-body :global(.np-text-field),
  .char-edit-body :global(.np-field),
  .char-edit-body :global(input),
  .char-edit-body :global(textarea) {
    min-width: 0;
    max-width: 100%;
    box-sizing: border-box;
  }

  .form-section {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
  }
</style>
