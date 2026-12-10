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
    serializeManifest,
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
    value: string;
    max: string;
  }

  interface EditableParamRow {
    id: number;
    label: string;
    value: string;
  }

  interface EditableEmotionRow {
    id: number;
    label: string;
    icon: string;
  }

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
  let initiativeInput = $state("");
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

      const profileDoc = parseToml(converted.profile_toml) as Record<
        string,
        unknown
      >;
      const statusDoc = parseToml(converted.status_toml) as Record<
        string,
        unknown
      >;

      const argProfileRoot =
        profileDoc.argenterie && typeof profileDoc.argenterie === "object"
          ? (profileDoc.argenterie as Record<string, unknown>)
          : {};
      const charTbl =
        argProfileRoot.character && typeof argProfileRoot.character === "object"
          ? (argProfileRoot.character as Record<string, unknown>)
          : {};
      const profTbl =
        argProfileRoot.profile && typeof argProfileRoot.profile === "object"
          ? (argProfileRoot.profile as Record<string, unknown>)
          : {};
      const paletteTbl =
        argProfileRoot["chat-palette"] &&
        typeof argProfileRoot["chat-palette"] === "object"
          ? (argProfileRoot["chat-palette"] as Record<string, unknown>)
          : {};

      const importedIcon =
        typeof charTbl.icon_url === "string" && charTbl.icon_url
          ? charTbl.icon_url
          : typeof profTbl.icon_url === "string"
            ? profTbl.icon_url
            : "";
      if (importedIcon) icon = importedIcon;

      memo = typeof profTbl.memo === "string" ? profTbl.memo : "";
      refUrl =
        typeof profTbl.external_url === "string" && profTbl.external_url
          ? profTbl.external_url
          : typeof charTbl.external_url === "string"
            ? charTbl.external_url
            : "";

      if (Array.isArray(paletteTbl.lines)) {
        chatPaletteText = paletteTbl.lines.map(String).join("\n");
      } else if (typeof paletteTbl.commands === "string") {
        chatPaletteText = paletteTbl.commands;
      }

      if (Array.isArray(profTbl.faces)) {
        emotionRows = profTbl.faces
          .filter((f): f is Record<string, unknown> =>
            Boolean(f && typeof f === "object"),
          )
          .map((f) => ({
            id: rowSeq++,
            label: String(f.label ?? ""),
            icon: String(f.icon_url ?? f.icon ?? ""),
          }))
          .filter((e) => e.label.length > 0);
      }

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
    const cleanName = name.trim();
    const parsedInitiative =
      initiativeInput.trim() === "" ? null : Number(initiativeInput.trim());

    const statuses: CharacterStatusEntry[] = statusRows
      .filter((r) => r.label.trim().length > 0)
      .map((r) => {
        const val = Number(r.value.trim() || "0");
        const maxTrim = r.max.trim();
        const maxVal = maxTrim === "" ? undefined : Number(maxTrim);
        return {
          label: r.label.trim(),
          value: Number.isFinite(val) ? val : 0,
          ...(maxVal !== undefined && Number.isFinite(maxVal)
            ? { max: maxVal }
            : {}),
        };
      });

    const parameters: CharacterParameterEntry[] = paramRows
      .filter((r) => r.label.trim().length > 0)
      .map((r) => {
        const raw = r.value.trim();
        let typedVal: string | number | boolean = raw;
        if (raw === "true") typedVal = true;
        else if (raw === "false") typedVal = false;
        else if (/^-?\d+(\.\d+)?$/.test(raw)) {
          const num = Number(raw);
          if (Number.isFinite(num)) typedVal = num;
        }
        return {
          label: r.label.trim(),
          value: typedVal,
        };
      });

    const emotions: CharacterEmotionEntry[] = emotionRows
      .filter((r) => r.label.trim().length > 0)
      .map((r) => ({
        label: r.label.trim(),
        ...(r.icon.trim() ? { icon: r.icon.trim() } : {}),
      }));

    const chatPalette = chatPaletteText
      .split(/\r?\n/)
      .map((line) => line.trimEnd())
      .filter((line) => line.length > 0);

    return {
      name: cleanName,
      ...(picture.trim() ? { picture: picture.trim() } : {}),
      ...(icon.trim() ? { icon: icon.trim() } : {}),
      initiative:
        parsedInitiative !== null && Number.isFinite(parsedInitiative)
          ? parsedInitiative
          : null,
      hideStatus,
      memo,
      refUrl: refUrl.trim(),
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

    const profileSet: Record<string, unknown> = {
      "argenterie.character.name": input.name,
      memo: input.memo ?? "",
      refUrl: input.refUrl ?? "",
      "argenterie.chat-palette.lines": JSON.stringify(input.chatPalette ?? []),
      "argenterie.profile.faces": JSON.stringify(
        (input.emotions ?? []).map((e) => ({
          label: e.label,
          ...(e.icon ? { icon_url: e.icon, icon: e.icon } : {}),
        })),
      ),
    };
    const profileDeletes: string[] = [];
    if (input.picture) {
      profileSet.picture = input.picture;
    } else {
      profileDeletes.push("picture", "argenterie.character.picture");
    }
    if (input.icon) {
      profileSet["argenterie.character.icon_url"] = input.icon;
      profileSet.icon = input.icon;
    } else {
      profileDeletes.push(
        "icon",
        "argenterie.character.icon_url",
        "argenterie.profile.icon_url",
      );
    }
    await store.mutateState(ch.profileStateAddr, profileSet, profileDeletes);

    // Build status set + deletes for removed rows
    const statusSet: Record<string, unknown> = {};
    const statusDeletes: string[] = [];
    if (input.initiative !== undefined && input.initiative !== null) {
      statusSet["argenterie.status.initiative"] = input.initiative;
    } else {
      statusDeletes.push("argenterie.status.initiative", "initiative");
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

    <!-- CCFOLIA Import Section -->
    <div class="ccfolia-bar">
      <div class="ccfolia-actions">
        <Button
          type="button"
          variant="tonal"
          disabled={busy}
          onclick={handleImportFromClipboard}
        >
          {#snippet start()}<Icon>content_paste_go</Icon>{/snippet}
          ccfolia 駒取り込み
        </Button>
        <Button
          type="button"
          variant="text"
          size="s"
          disabled={busy}
          onclick={() => (showCcfoliaPaste = !showCcfoliaPaste)}
        >
          {showCcfoliaPaste ? "貼り付け欄を閉じる" : "JSON を貼り付け"}
        </Button>
      </div>
      {#if ccfoliaStatus}
        <span class="ccfolia-ok">{ccfoliaStatus}</span>
      {/if}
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

    <Divider />

    <!-- Profile Fields -->
    <section class="form-section">
      <h3 class="section-title">プロフィール</h3>

      <TextField
        label="キャラクター名"
        variant="outlined"
        bind:value={name}
        required
        disabled={busy}
      />

      <div class="visual-pickers-row">
        <!-- IconImagePicker -->
        <div class="picker-block">
          <span class="field-label">アイコン</span>
          <div class="picker-control-row">
            <Card
              variant="outlined"
              class="icon-image-picker-card"
              aria-label="アイコン画像を選択"
              onclick={() => openAssetPicker({ kind: "icon" })}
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
                  <Icon>add_photo_alternate</Icon>
                </div>
              {/if}
            </Card>
            {#if icon}
              <IconButton
                type="button"
                variant="text"
                size="s"
                aria-label="アイコンを削除"
                onclick={() => (icon = "")}
              >
                <Icon>close</Icon>
              </IconButton>
            {/if}
          </div>
        </div>

        <!-- Picture tin picker -->
        <div class="picker-block grow-block">
          <span class="field-label">立ち絵（Picture）</span>
          <div class="picker-control-row">
            {#if pictureUrl}
              <img
                class="picture-preview-img"
                src={pictureUrl}
                alt="立ち絵プレビュー"
              />
            {/if}
            <Button
              type="button"
              variant="outlined"
              disabled={busy}
              onclick={() => openAssetPicker({ kind: "picture" })}
            >
              {#snippet start()}<Icon>image</Icon>{/snippet}
              立ち絵を選択
            </Button>
            {#if picture}
              <IconButton
                type="button"
                variant="text"
                size="s"
                aria-label="立ち絵を削除"
                onclick={() => (picture = "")}
              >
                <Icon>close</Icon>
              </IconButton>
            {/if}
          </div>
        </div>
      </div>

      <div class="switch-row">
        <div class="switch-label-group">
          <span class="switch-title">キャラクター情報を秘匿</span>
          <span class="switch-desc"> 所有者以外からステータスを隠します </span>
        </div>
        <Switch
          bind:selected={hideStatus}
          icons="both"
          aria-label="キャラクター情報を秘匿"
          disabled={busy}
        />
      </div>
    </section>

    <Divider />

    <!-- Status & Parameters -->
    <section class="form-section">
      <h3 class="section-title">ステータス・パラメータ</h3>

      <div class="two-col-fields">
        <TextField
          label="イニシアチブ"
          type="number"
          variant="outlined"
          bind:value={initiativeInput}
          disabled={busy}
        />
        <TextField
          label="参照 URL"
          type="url"
          variant="outlined"
          bind:value={refUrl}
          placeholder="https://..."
          disabled={busy}
        />
      </div>

      <TextField
        label="メモ"
        type="textarea"
        variant="outlined"
        minLines={2}
        maxLines={5}
        bind:value={memo}
        disabled={busy}
      />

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
        supportingText="1行につき1コマンドを入力します"
        disabled={busy}
      />
    </section>
  </div>

  {#snippet actions()}
    {#if isEditMode && character}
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

  .ccfolia-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .ccfolia-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .ccfolia-ok {
    font-size: 0.8125rem;
    color: var(--np-color-primary);
    font-weight: 500;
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
  }

  .form-section {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
  }

  .section-title {
    margin: 0;
    font-size: 1rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .visual-pickers-row {
    display: flex;
    align-items: flex-start;
    gap: 1.25rem;
    flex-wrap: wrap;
  }

  .picker-block {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
  }

  .grow-block {
    flex: 1 1 14rem;
  }

  .field-label {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .picker-control-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  :global(.icon-image-picker-card) {
    width: 4.5rem;
    height: 4.5rem;
    overflow: hidden;
    border-radius: var(--np-shape-corner-medium);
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
    width: 4.5rem;
    height: 4.5rem;
    object-fit: cover;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
  }

  :global(.icon-image-picker-card:hover) .icon-picker-img {
    transform: scale(1.1);
  }

  .picker-placeholder {
    width: 4.5rem;
    height: 4.5rem;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--np-color-on-surface-variant);
  }

  .picture-preview-img {
    width: 3.5rem;
    height: 3.5rem;
    border-radius: var(--np-shape-corner-small);
    object-fit: contain;
    background: var(--np-color-surface-container-highest);
  }

  .switch-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
  }

  .switch-label-group {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
  }

  .switch-title {
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
  }

  .switch-desc {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .two-col-fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
    gap: 0.75rem;
  }

  .dynamic-group {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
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
  }

  .status-row {
    grid-template-columns: 1.4fr 1fr 1fr auto;
  }

  .param-row {
    grid-template-columns: 1fr 1fr auto;
  }

  .emotion-row {
    grid-template-columns: 1fr auto auto;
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
    .status-row,
    .param-row,
    .emotion-row {
      grid-template-columns: 1fr;
    }
  }
</style>
