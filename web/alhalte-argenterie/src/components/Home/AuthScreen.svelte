<script lang="ts">
  import {
    Button,
    Card,
    IconButton,
    LinearProgress,
    SegmentedButton,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import logoBlack from '../../../assets/logo-black.png';
  import logoWhite from '../../../assets/logo-white.png';
  import { AlhalteApiError, type AlhalteApi } from '../../lib/api';
  import type { RequirementResponse, SessionInfo } from '../../lib/types';
  import { encodeIconToWebpBase64 } from '../../utils/image';

  interface Props {
    api: AlhalteApi;
    initializing: boolean;
    allowRegister: boolean;
    requirement: RequirementResponse | null;
    onAuthenticated: (session: SessionInfo) => void | Promise<void>;
  }

  let {
    api,
    initializing,
    allowRegister,
    requirement,
    onAuthenticated,
  }: Props = $props();

  let busy = $state(false);
  let authMode = $state<'login' | 'register'>('login');
  let username = $state('');
  let password = $state('');
  let dispname = $state('');
  let iconBase64 = $state<string | undefined>(undefined);
  let iconPreviewUrl = $state<string | null>(null);
  let iconFileInput = $state<HTMLInputElement | undefined>(undefined);
  let authError = $state<string | null>(null);

  const USERNAME_REGEX = /^[a-z0-9_]{3,32}$/;

  $effect(() => {
    if (!allowRegister && authMode === 'register') {
      authMode = 'login';
    }
  });

  const usernameIssues = $derived.by(() => {
    const trimmed = username.trim();
    if (!trimmed) return [];
    if (!USERNAME_REGEX.test(trimmed)) {
      return [
        {
          message: '半角小文字英数字とアンダースコア（3〜32文字）で入力してください',
        },
      ];
    }
    return [];
  });

  async function handleIconFileChange(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    authError = null;
    try {
      const { base64, dataUrl } = await encodeIconToWebpBase64(file);
      iconBase64 = base64;
      iconPreviewUrl = dataUrl;
    } catch (err) {
      authError =
        err instanceof Error ? err.message : 'アイコン画像の変換に失敗しました';
    } finally {
      input.value = '';
    }
  }

  function clearIcon(): void {
    iconBase64 = undefined;
    iconPreviewUrl = null;
  }

  async function handleAuthSubmit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    authError = null;

    const cleanUser = username.trim();
    if (!USERNAME_REGEX.test(cleanUser)) {
      authError =
        'ユーザ名は半角小文字英数字とアンダースコア（3〜32文字）で入力してください';
      return;
    }
    if (!password) {
      authError = 'パスワードを入力してください';
      return;
    }
    if (authMode === 'register' && !dispname.trim()) {
      authError = '表示名を入力してください';
      return;
    }

    busy = true;
    try {
      if (authMode === 'register') {
        if (!allowRegister) {
          authError = '新規アカウント作成は現在無効です';
          return;
        }
        await api.register({
          username: cleanUser,
          password,
          dispname: dispname.trim(),
          ...(iconBase64 ? { icon: iconBase64 } : {}),
        });
      }

      const session = await api.auth(cleanUser, password);
      password = '';
      await onAuthenticated(session);
    } catch (err) {
      if (err instanceof AlhalteApiError) {
        if (err.status === 401) {
          authError = 'ユーザ名またはパスワードが正しくありません';
        } else if (err.status === 403) {
          authError = 'この操作は許可されていません';
        } else if (err.status === 409) {
          authError = 'このユーザ名は既に使用されています';
        } else {
          authError = err.body || err.message;
        }
      } else {
        authError = err instanceof Error ? err.message : '認証に失敗しました';
      }
    } finally {
      busy = false;
    }
  }
</script>

<main class="auth-root">
  <div class="auth-shell">
    <header class="auth-header">
      <div class="logo-wrap">
        <img
          class="logo logo-light"
          src={logoBlack}
          alt="Alhalte Argenterie"
        />
        <img
          class="logo logo-dark"
          src={logoWhite}
          alt="Alhalte Argenterie"
        />
      </div>
    </header>

    {#if initializing}
      <Card variant="elevated" class="home-card">
        <div class="loading-box">
          <LinearProgress indeterminate />
          <span class="muted">セッションを確認中...</span>
        </div>
      </Card>
    {:else}
      <Card variant="elevated" class="home-card">
        <div class="card-stack">
          <SegmentedButton
            name="home-auth-mode"
            bind:group={authMode}
            options={[
              { value: 'login', label: 'ログイン' },
              {
                value: 'register',
                label: 'アカウント作成',
                disabled: !allowRegister,
              },
            ]}
          />

          {#if !allowRegister}
            <p class="policy-note">
              このサーバーでは新規アカウント登録が無効化されています。
            </p>
          {/if}

          <form class="auth-form" onsubmit={handleAuthSubmit}>
            <TextField
              label="ユーザ名"
              prefixText="@"
              variant="outlined"
              bind:value={username}
              issues={usernameIssues}
              supportingText={requirement?.login.username ??
                '3〜32文字、小文字英数字と_が利用できます'}
              autocomplete="username"
              required
              disabled={busy}
            />

            <TextField
              label="パスワード"
              type="password"
              variant="outlined"
              bind:value={password}
              autocomplete={authMode === 'register'
                ? 'new-password'
                : 'current-password'}
              required
              disabled={busy}
            />

            {#if authMode === 'register'}
              <TextField
                label="表示名"
                variant="outlined"
                bind:value={dispname}
                required
                disabled={busy}
              />

              <div class="icon-upload-row">
                <div class="icon-preview-box">
                  {#if iconPreviewUrl}
                    <img
                      class="avatar-preview"
                      src={iconPreviewUrl}
                      alt="アイコンプレビュー"
                    />
                  {:else}
                    <div class="avatar-placeholder">
                      <Icon>account_circle</Icon>
                    </div>
                  {/if}
                </div>
                <div class="icon-upload-actions">
                  <input
                    bind:this={iconFileInput}
                    type="file"
                    accept="image/*"
                    class="hidden-file-input"
                    onchange={handleIconFileChange}
                  />
                  <Button
                    type="button"
                    variant="tonal"
                    disabled={busy}
                    onclick={() => iconFileInput?.click()}
                  >
                    {#snippet start()}<Icon>upload</Icon>{/snippet}
                    アイコンを選択（任意）
                  </Button>
                  {#if iconPreviewUrl}
                    <IconButton
                      type="button"
                      variant="text"
                      aria-label="アイコンをクリア"
                      onclick={clearIcon}
                    >
                      <Icon>close</Icon>
                    </IconButton>
                  {/if}
                </div>
              </div>
            {/if}

            {#if authError}
              <div class="error-banner" role="alert">
                <Icon>error</Icon>
                <span>{authError}</span>
              </div>
            {/if}

            <div class="form-submit-row">
              <Button type="submit" variant="filled" disabled={busy}>
                {#snippet start()}
                  <Icon>
                    {authMode === 'register' ? 'person_add' : 'login'}
                  </Icon>
                {/snippet}
                {authMode === 'register'
                  ? 'アカウントを作成してログイン'
                  : 'ログイン'}
              </Button>
            </div>
          </form>
        </div>
      </Card>
    {/if}
  </div>
</main>

<style>
  .logo-dark {
    display: none;
  }

  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-theme='light'])) .logo-light {
      display: none;
    }
    :global(:root:not([data-theme='light'])) .logo-dark {
      display: block;
    }
  }

  :global(:root[data-theme='dark']) .logo-light {
    display: none;
  }
  :global(:root[data-theme='dark']) .logo-dark {
    display: block;
  }
  :global(:root[data-theme='light']) .logo-light {
    display: block;
  }
  :global(:root[data-theme='light']) .logo-dark {
    display: none;
  }

  .auth-root {
    min-height: 100dvh;
    background: var(--np-color-background);
    color: var(--np-color-on-background);
    display: flex;
    justify-content: center;
    padding: 2rem 1rem 4rem;
    box-sizing: border-box;
  }

  .auth-shell {
    width: 100%;
    max-width: 44rem;
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .auth-header {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.5rem;
    padding-top: 1rem;
  }

  .logo-wrap {
    display: flex;
    justify-content: center;
  }

  .logo {
    max-width: min(22rem, 80vw);
    height: auto;
    object-fit: contain;
  }

  :global(.home-card) {
    width: 100%;
  }

  .loading-box,
  .card-stack {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding: 1.25rem;
  }

  .auth-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .policy-note {
    margin: 0;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface-variant);
    font-size: 0.875rem;
  }

  .icon-upload-row {
    display: flex;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .icon-preview-box {
    flex: none;
  }

  .avatar-preview,
  .avatar-placeholder {
    width: 3rem;
    height: 3rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-weight: 600;
    font-size: 1.125rem;
  }

  .icon-upload-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .hidden-file-input {
    display: none;
  }

  .muted {
    margin: 0;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .error-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.75rem 0.875rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
    line-height: 1.4;
  }

  .form-submit-row {
    display: flex;
    justify-content: flex-end;
  }
</style>
