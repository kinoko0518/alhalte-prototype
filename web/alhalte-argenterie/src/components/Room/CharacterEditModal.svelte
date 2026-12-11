<script lang="ts" module>
  import type { CreateCharacterInput } from "../../lib/roomStore.svelte";

  export interface CharacterEditSavePayload {
    mode: "create" | "edit";
    characterId?: string;
    input: CreateCharacterInput;
  }
</script>

<script lang="ts">
  import { parse as parseToml } from "smol-toml";
  import {
    Button,
    Card,
    Dialog,
    Divider,
    IconButton,
    LinearProgress,
    Switch,
    TextField,
  } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import type { AlhalteApi } from "../../lib/api";
  import { convertCcfoliaCharacter } from "../../lib/orfevre";
  import { resolveAssetUrl } from "../../lib/resolvers";
  import {
    BINDING_CHARACTER_STATUS,
    PERM_ALL,
    PERM_READ,
    PERM_READ_WRITE,
    SCHEME_CHARACTER,
    parseCcfoliaProfileToml,
    serializeManifest,
    toCanonicalProfileEntries,
    type RoomStore,
  } from "../../lib/roomStore.svelte";
  import type {
    CharacterEmotionEntry,
    CharacterParameterEntry,
    CharacterStatusEntry,
    CharacterView,
  } from "../../lib/types";
  import AssetPickerModal from "./AssetPickerModal.svelte";

  interface Props {
    open?: boolean;
    store?: RoomStore;
    api: AlhalteApi;
    character?: CharacterView | null;
    onSave?: (payload: CharacterEditSavePayload) => void | Promise<void>;
    onDelete?: (character: CharacterView) => void | Promise<void>;
    onCancel?: () => void;
  }

  interface EditableStatusRow {
    id: number;
    label: string;
    value: string | number | null;
    max: string | number | null;
  }

  interface EditableParamRow {
    id: number;
    label: string;
    value: string | number | null;
  }

  interface EditableEmotionRow {
    id: number;
    label: string;
    icon: string;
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

  const SCHEME_TOMBSTONE = "argenterie.tombstone";

  let rowSeq = 1;
  let busy = $state(false);
  let errorMessage = $state<string | null>(null);
  let deleteConfirmOpen = $state(false);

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

      const statusDoc = parseToml(converted.status_toml) as Record<
        string,
        unknown
      >;

      const normalizedProfile = parseCcfoliaProfileToml(
        converted.profile_toml,
        converted.name,
      );
      if (normalizedProfile.icon) icon = normalizedProfile.icon;
      memo = normalizedProfile.memo;
      refUrl = normalizedProfile.externalUrl;
      chatPaletteText = normalizedProfile.chatPalette.join("\n");
      emotionRows = normalizedProfile.faces.map((f) => ({
        id: rowSeq++,
        label: f.label,
        icon: f.icon ?? f.picture ?? "",
      }));

      const argStatusRoot =
        statusDoc.argenterie && typeof statusDoc.argenterie === "object"
          ? (statusDoc.argenterie as Record<string, unknown>)
          : {};
      const stTbl =
        argStatusRoot.status && typeof argStatusRoot.status === "object"
          ? (argStatusRoot.status as Record<string, unknown>)
          : {};
      const prTbl =
        argStatusRoot.parameter && typeof argStatusRoot.parameter === "object"
          ? (argStatusRoot.parameter as Record<string, unknown>)
          : {};

      if (
        typeof stTbl.initiative === "number" ||
        typeof stTbl.initiative === "bigint"
      ) {
        initiativeInput = String(stTbl.initiative);
      }

      const nextStatuses: EditableStatusRow[] = [];
      for (const [k, v] of Object.entries(stTbl)) {
        if (k === "initiative") continue;
        if (v && typeof v === "object" && !Array.isArray(v)) {
          const obj = v as Record<string, unknown>;
          nextStatuses.push({
            id: rowSeq++,
            label: k,
            value: obj.value !== undefined ? String(obj.value) : "0",
            max: obj.max !== undefined ? String(obj.max) : "",
          });
        }
      }
      statusRows = nextStatuses;

      const nextParams: EditableParamRow[] = [];
      for (const [k, v] of Object.entries(prTbl)) {
        nextParams.push({
          id: rowSeq++,
          label: k,
          value: v !== undefined && v !== null ? String(v) : "",
        });
      }
      paramRows = nextParams;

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

  async function persistEditMode(
    ch: CharacterView,
    input: CreateCharacterInput,
  ): Promise<void> {
    if (!store) return;

    const profileSet = toCanonicalProfileEntries({
      name: input.name,
      picture: input.picture,
      icon: input.icon,
      memo: input.memo ?? "",
      externalUrl: input.refUrl ?? "",
      chatPalette: input.chatPalette ?? [],
      faces: (input.emotions ?? []).map((e) => ({
        label: e.label,
        ...(e.icon ? { icon: e.icon } : {}),
      })),
    });
    const profileDeletes: string[] = [];
    if (!input.picture) {
      profileDeletes.push("picture");
    }
    if (!input.icon) {
      profileDeletes.push("icon");
    }
    await store.mutateState(ch.profileStateAddr, profileSet, profileDeletes);

    // Build status set + deletes for removed rows
    const statusSet: Record<string, unknown> = {};
    const statusDeletes: string[] = [];
    if (input.initiative !== undefined && input.initiative !== null) {
      statusSet["argenterie.status.initiative"] = input.initiative;
    } else {
      statusDeletes.push("argenterie.status.initiative");
    }

    const newStatusLabels = new Set((input.statuses ?? []).map((s) => s.label));
    for (const prevSt of ch.statuses) {
      if (!newStatusLabels.has(prevSt.label)) {
        statusDeletes.push(
          `argenterie.status.${prevSt.label}.value`,
          `argenterie.status.${prevSt.label}.max`,
        );
      }
    }
    for (const st of input.statuses ?? []) {
      statusSet[`argenterie.status.${st.label}.value`] = st.value;
      if (st.max !== undefined) {
        statusSet[`argenterie.status.${st.label}.max`] = st.max;
      } else {
        statusDeletes.push(`argenterie.status.${st.label}.max`);
      }
    }

    const newParamLabels = new Set(
      (input.parameters ?? []).map((p) => p.label),
    );
    for (const prevPr of ch.parameters) {
      if (!newParamLabels.has(prevPr.label)) {
        statusDeletes.push(`argenterie.parameter.${prevPr.label}`);
      }
    }
    for (const pr of input.parameters ?? []) {
      statusSet[`argenterie.parameter.${pr.label}`] = pr.value;
    }

    if (
      ch.canWriteStatus &&
      (Object.keys(statusSet).length > 0 || statusDeletes.length > 0)
    ) {
      await store.mutateState(ch.statusStateAddr, statusSet, statusDeletes);
    }

    // Update character manifest name & status auth (0b110 vs 0b000 with owner-only)
    const manifest = store.manifests.find(
      (m) => m.manifestId === ch.manifestId,
    );
    if (manifest) {
      const uid = store.currentUserId?.toLowerCase();
      const targetDefaultStatusAuth = input.hideStatus
        ? 0b000
        : PERM_READ_WRITE;
      const nextStates = manifest.states.map((s) => {
        if (s.binding !== BINDING_CHARACTER_STATUS) {
          return { binding: s.binding, ptr: s.ptr, auth: s.auth };
        }
        const nextUsers = { ...s.auth.users };
        if (uid && !(uid in nextUsers)) {
          nextUsers[uid] = PERM_ALL;
        }
        return {
          binding: s.binding,
          ptr: s.ptr,
          auth: {
            default: targetDefaultStatusAuth,
            users: nextUsers,
          },
        };
      });

      const body = serializeManifest({
        meta: {
          scheme: manifest.scheme ?? SCHEME_CHARACTER,
          name: input.name,
          parents: manifest.parents,
          extra: manifest.extraMeta,
          auth: manifest.metaAuth ?? {
            default: PERM_READ,
            users: uid ? { [uid]: PERM_ALL } : {},
          },
        },
        states: nextStates,
        channels: manifest.channels.map((c) => ({
          binding: c.binding,
          ptr: c.ptr,
          auth: c.auth,
        })),
      });
      await api.setManifest(store.roomId, ch.manifestId, body);
    }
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
          await persistEditMode(character, input);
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

  async function tombstoneCharacterManifest(ch: CharacterView): Promise<void> {
    if (!store) return;
    const manifest = store.manifests.find(
      (m) => m.manifestId === ch.manifestId,
    );
    const uid = store.currentUserId?.toLowerCase();
    const body = serializeManifest({
      meta: {
        scheme: SCHEME_TOMBSTONE,
        name: ch.name,
        parents: manifest?.parents,
        extra: manifest?.extraMeta,
        auth: manifest?.metaAuth ?? {
          default: PERM_READ,
          users: uid ? { [uid]: PERM_ALL } : {},
        },
      },
      states: (manifest?.states ?? []).map((s) => ({
        binding: s.binding,
        ptr: s.ptr,
        auth: s.auth,
      })),
      channels: (manifest?.channels ?? []).map((c) => ({
        binding: c.binding,
        ptr: c.ptr,
        auth: c.auth,
      })),
    });
    await api.setManifest(store.roomId, ch.manifestId, body);
  }

  async function handleConfirmDelete(): Promise<void> {
    if (!character) return;
    busy = true;
    errorMessage = null;
    try {
      const storeWithOptionalDelete = store as
        | (RoomStore & { deleteCharacter?: (id: string) => Promise<void> })
        | undefined;
      if (onDelete) {
        await onDelete(character);
      } else if (
        typeof storeWithOptionalDelete?.deleteCharacter === "function"
      ) {
        await storeWithOptionalDelete.deleteCharacter(character.manifestId);
      } else if (store) {
        await tombstoneCharacterManifest(character);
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

    <!-- Hero 2-column profile layout (sketch right) -->
    <div class="hero-profile-grid">
      <!-- Left: Tall standing picture picker -->
      <div class="standing-picker-wrap">
        <Card
          variant="outlined"
          class="standing-picture-card"
          aria-label="立ち絵を選択"
          onclick={() => {
            if (!busy && canUseAssets) openAssetPicker({ kind: "picture" });
          }}
        >
          {#if pictureUrl}
            <img
              class="standing-preview-img"
              src={pictureUrl}
              alt="立ち絵プレビュー"
            />
          {:else}
            <div class="standing-placeholder">
              <Icon>person</Icon>
              <span>立ち絵を選択</span>
            </div>
          {/if}
        </Card>
        {#if picture}
          <IconButton
            type="button"
            variant="tonal"
            size="s"
            class="picker-clear-btn"
            aria-label="立ち絵を削除"
            disabled={busy}
            onclick={(e) => {
              e.stopPropagation();
              picture = "";
            }}
          >
            <Icon>close</Icon>
          </IconButton>
        {/if}
      </div>

      <!-- Right: Name + Icon, Hide Status, Ref URL, Initiative, ccfolia import -->
      <div class="hero-fields-col">
        <div class="name-icon-row">
          <div class="name-field-wrap">
            <TextField
              label="キャラ名"
              variant="outlined"
              bind:value={name}
              required
              disabled={busy}
            />
          </div>
          <div class="icon-picker-wrap">
            <Card
              variant="outlined"
              class="icon-image-picker-card"
              aria-label="アイコン画像を選択"
              onclick={() => {
                if (!busy && canUseAssets) openAssetPicker({ kind: "icon" });
              }}
            >
              {@const iconUrl = resolveAssetUrl(icon, api)}
              {#if iconUrl}
                <img
                  class="icon-picker-img"
                  src={iconUrl}
                  alt="キャラクターアイコン"
                />
              {:else}
                <div class="picker-placeholder">
                  <span>アイコン</span>
                </div>
              {/if}
            </Card>
            {#if icon}
              <IconButton
                type="button"
                variant="tonal"
                size="s"
                class="icon-clear-btn"
                aria-label="アイコンを削除"
                disabled={busy}
                onclick={(e) => {
                  e.stopPropagation();
                  icon = "";
                }}
              >
                <Icon>close</Icon>
              </IconButton>
            {/if}
          </div>
        </div>

        <div class="hero-inline-row">
          <span class="hero-row-label">ステータスを秘匿</span>
          <Switch
            bind:selected={hideStatus}
            icons="both"
            aria-label="ステータスを秘匿"
            disabled={busy}
          />
        </div>

        <TextField
          label="参照URL"
          type="url"
          variant="outlined"
          bind:value={refUrl}
          placeholder="https://..."
          disabled={busy}
        />

        <div class="hero-inline-row">
          <span class="hero-row-label">イニシアチブ</span>
          <div class="initiative-field-wrap">
            <TextField
              aria-label="イニシアチブ"
              type="number"
              variant="outlined"
              bind:value={initiativeInput}
              disabled={busy}
            />
          </div>
        </div>

        <div class="ccfolia-row">
          {#if ccfoliaStatus}
            <span class="ccfolia-ok">{ccfoliaStatus}</span>
          {/if}
          <Button
            type="button"
            variant="tonal"
            size="s"
            disabled={busy}
            onclick={handleImportFromClipboard}
          >
            ccfolia駒取り込み
          </Button>
        </div>
      </div>
    </div>

    {#if showCcfoliaPaste}
      <div class="ccfolia-paste-panel">
        <TextField
          type="textarea"
          label="ccfolia 駒 JSON"
          variant="outlined"
          minLines={3}
          maxLines={6}
          bind:value={ccfoliaJsonText}
          placeholder={'{"kind":"character","data":{"name":"..."}}'}
        />
        <div class="paste-confirm-row">
          <Button
            type="button"
            variant="text"
            size="s"
            onclick={() => (showCcfoliaPaste = false)}
          >
            閉じる
          </Button>
          <Button
            type="button"
            variant="filled"
            size="s"
            disabled={!ccfoliaJsonText.trim()}
            onclick={() => applyCcfoliaJson(ccfoliaJsonText)}
          >
            JSON から取り込む
          </Button>
        </div>
      </div>
    {/if}

    <!-- Memo -->
    <TextField
      label="メモ"
      type="textarea"
      variant="outlined"
      minLines={3}
      maxLines={6}
      bind:value={memo}
      disabled={busy}
    />

    <Divider />

    <!-- Status, Parameters, Emotions & Chat Palette -->
    <section class="form-section">
      <!-- Dynamic Status Rows -->
      <div class="dynamic-group">
        <div class="dynamic-group-header">
          <span class="field-label">ステータス</span>
          <Button
            type="button"
            variant="tonal"
            size="s"
            disabled={busy}
            onclick={addStatusRow}
          >
            {#snippet start()}<Icon>add</Icon>{/snippet}
            ステータス追加
          </Button>
        </div>

        {#each statusRows as row (row.id)}
          <div class="dynamic-row status-row">
            <TextField
              label="項目名"
              variant="outlined"
              bind:value={row.label}
              disabled={busy}
            />
            <TextField
              label="現在値"
              type="number"
              variant="outlined"
              bind:value={row.value}
              disabled={busy}
            />
            <TextField
              label="最大値"
              type="number"
              variant="outlined"
              bind:value={row.max}
              disabled={busy}
            />
            <IconButton
              type="button"
              variant="text"
              aria-label="ステータス行を削除"
              disabled={busy}
              onclick={() => removeStatusRow(row.id)}
            >
              <Icon>delete</Icon>
            </IconButton>
          </div>
        {/each}
      </div>

      <!-- Dynamic Parameter Rows -->
      <div class="dynamic-group">
        <div class="dynamic-group-header">
          <span class="field-label">パラメータ</span>
          <Button
            type="button"
            variant="tonal"
            size="s"
            disabled={busy}
            onclick={addParamRow}
          >
            {#snippet start()}<Icon>add</Icon>{/snippet}
            パラメータ追加
          </Button>
        </div>

        {#each paramRows as row (row.id)}
          <div class="dynamic-row param-row">
            <TextField
              label="パラメータ名"
              variant="outlined"
              bind:value={row.label}
              disabled={busy}
            />
            <TextField
              label="値"
              variant="outlined"
              bind:value={row.value}
              disabled={busy}
            />
            <IconButton
              type="button"
              variant="text"
              aria-label="パラメータ行を削除"
              disabled={busy}
              onclick={() => removeParamRow(row.id)}
            >
              <Icon>delete</Icon>
            </IconButton>
          </div>
        {/each}
      </div>

      <!-- Dynamic Emotions Rows -->
      <div class="dynamic-group">
        <div class="dynamic-group-header">
          <span class="field-label">表情差分</span>
          <Button
            type="button"
            variant="tonal"
            size="s"
            disabled={busy}
            onclick={addEmotionRow}
          >
            {#snippet start()}<Icon>add</Icon>{/snippet}
            表情追加
          </Button>
        </div>

        {#each emotionRows as row (row.id)}
          {@const emotionUrl = resolveAssetUrl(row.icon, api)}
          <div class="dynamic-row emotion-row">
            <TextField
              label="表情名"
              variant="outlined"
              bind:value={row.label}
              disabled={busy}
            />
            <div class="emotion-tin-cell">
              {#if emotionUrl}
                <img
                  class="emotion-preview-img"
                  src={emotionUrl}
                  alt={row.label || "表情アイコン"}
                />
              {/if}
              {#if canUseAssets}
                <Button
                  type="button"
                  variant="outlined"
                  size="s"
                  disabled={busy}
                  onclick={() =>
                    openAssetPicker({ kind: "emotion", rowId: row.id })}
                >
                  {#snippet start()}<Icon>face</Icon>{/snippet}
                  画像選択
                </Button>
              {/if}
            </div>
            <IconButton
              type="button"
              variant="text"
              aria-label="表情行を削除"
              disabled={busy}
              onclick={() => removeEmotionRow(row.id)}
            >
              <Icon>delete</Icon>
            </IconButton>
          </div>
        {/each}
      </div>

      <!-- Chat Palette -->
      <TextField
        label="チャットパレット"
        type="textarea"
        variant="outlined"
        minLines={3}
        maxLines={8}
        bind:value={chatPaletteText}
        disabled={busy}
      />
    </section>
  </div>

  {#snippet actions()}
    {#if isEditMode && character && (!store || store.canDeleteCharacter(character))}
      <IconButton
        type="button"
        variant="text"
        class="char-delete-icon-btn"
        aria-label="キャラクターを削除"
        disabled={busy}
        onclick={() => (deleteConfirmOpen = true)}
      >
        <Icon>delete</Icon>
      </IconButton>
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
</Dialog>

<Dialog
  bind:open={deleteConfirmOpen}
  headline="キャラクターを削除"
  supportingText={character ? `"${character.name}" を削除しますか？` : ""}
>
  {#snippet icon()}
    <Icon class="char-delete-dialog-icon">delete</Icon>
  {/snippet}
  {#snippet actions()}
    <Button
      type="button"
      variant="text"
      disabled={busy}
      onclick={() => (deleteConfirmOpen = false)}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      class="char-delete-confirm-btn"
      disabled={busy}
      onclick={handleConfirmDelete}
    >
      削除
    </Button>
  {/snippet}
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

  :global(.char-delete-icon-btn) {
    margin-inline-end: auto;
    color: var(--np-color-error);
    --np-icon-button-icon-color: var(--np-color-error);
  }

  :global(.char-delete-dialog-icon) {
    color: var(--np-color-error);
  }

  :global(.char-delete-confirm-btn) {
    --np-filled-button-container-color: var(--np-color-error);
    --np-filled-button-label-text-color: var(--np-color-on-error);
  }

  .char-edit-body {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-block: 0.5rem;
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

  .error-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
  }

  .hero-profile-grid {
    display: grid;
    grid-template-columns: minmax(7.5rem, 11rem) minmax(0, 1fr);
    gap: 1rem;
    align-items: stretch;
    min-width: 0;
  }

  .standing-picker-wrap {
    position: relative;
    display: flex;
    min-width: 0;
  }

  :global(.standing-picture-card) {
    width: 100%;
    height: 100%;
    min-height: 14rem;
    overflow: hidden;
    border-radius: var(--np-shape-corner-large, 16px);
    background: var(--np-color-surface-container-low);
    --np-outlined-card-container-shape: var(--np-shape-corner-large, 16px);
    --np-outlined-card-container-color: var(--np-color-surface-container-low);
  }

  :global(.standing-picture-card .np-card-content) {
    margin: 0;
    width: 100%;
    height: 100%;
    min-width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .standing-preview-img {
    width: 100%;
    height: 100%;
    max-height: 18rem;
    object-fit: contain;
    display: block;
  }

  .standing-placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.375rem;
    padding: 0.75rem;
    color: var(--np-color-on-surface-variant);
    font-size: 0.75rem;
    font-weight: 500;
    text-align: center;
  }

  :global(.picker-clear-btn) {
    position: absolute;
    top: 0.375rem;
    right: 0.375rem;
    z-index: 2;
  }

  .hero-fields-col {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    min-width: 0;
  }

  .name-icon-row {
    display: flex;
    align-items: stretch;
    gap: 0.625rem;
    min-width: 0;
  }

  .name-field-wrap {
    flex: 1 1 auto;
    min-width: 0;
  }

  .icon-picker-wrap {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
  }

  :global(.icon-image-picker-card) {
    width: 3.5rem;
    height: 3.5rem;
    overflow: hidden;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
  }

  :global(.icon-image-picker-card .np-card-content) {
    margin: 0;
    width: 100%;
    height: 100%;
    min-width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .icon-picker-img {
    width: 3.5rem;
    height: 3.5rem;
    object-fit: cover;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
  }

  :global(.icon-image-picker-card:hover) .icon-picker-img {
    transform: scale(1.08);
  }

  .picker-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--np-color-on-surface-variant);
    font-size: 0.6875rem;
    font-weight: 500;
    text-align: center;
    line-height: 1.15;
    padding: 0.25rem;
    box-sizing: border-box;
  }

  :global(.icon-clear-btn) {
    position: absolute;
    top: -0.375rem;
    right: -0.375rem;
    z-index: 2;
    transform: scale(0.75);
  }

  .hero-inline-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-width: 0;
  }

  .hero-row-label {
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
  }

  .initiative-field-wrap {
    width: 6.5rem;
    flex: none;
  }

  .ccfolia-row {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-top: auto;
  }

  .ccfolia-ok {
    font-size: 0.75rem;
    color: var(--np-color-primary);
    font-weight: 500;
    margin-inline-end: auto;
  }

  .ccfolia-paste-panel {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
  }

  .paste-confirm-row {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }

  .form-section {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
  }

  .field-label {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .dynamic-group {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
  }

  .dynamic-group-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .dynamic-row {
    display: grid;
    gap: 0.5rem;
    align-items: center;
    min-width: 0;
  }

  .status-row {
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) minmax(0, 1fr) auto;
  }

  .param-row {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
  }

  .emotion-row {
    grid-template-columns: minmax(0, 1fr) auto auto;
  }

  .emotion-tin-cell {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .emotion-preview-img {
    width: 2.25rem;
    height: 2.25rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
  }

  @media (width < 600px) {
    .hero-profile-grid {
      grid-template-columns: 1fr;
    }
    :global(.standing-picture-card) {
      min-height: 9rem;
      max-height: 12rem;
    }
    .standing-preview-img {
      max-height: 11rem;
    }
    .status-row,
    .param-row,
    .emotion-row {
      grid-template-columns: 1fr;
    }
  }
</style>
