/**
 * Tests for Issue #298: BGM setting and invalid polyval tag prevention across rooms.
 *
 * References:
 * - Issue #298: BGM設定時のinvalid polyval tagエラー
 * - ARCHITECTURE.md: "部屋鍵・WrappedKey の整合性と invalid polyval tag の防止 (Issue #298)"
 */
import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, unmount } from "svelte";
import SceneSettingsTab from "../src/components/Control/tabs/SceneSettingsTab.svelte";
import {
  createDefaultJuices,
  uploadSceneBgm,
} from "../src/utils/sceneSettings.js";
import { addAsset, clearAssets, loadAssets } from "../src/utils/assets.js";
import {
  saveRecentRoom,
  getRecentRooms,
} from "../src/utils/recentRooms.js";
import {
  saveVisitedRoom,
  getVisitedRooms,
  resolveRoomFromLocation,
} from "../src/utils/home.js";
import {
  AudioManager,
  type AudioElementLike,
} from "../src/utils/audio.js";
import { asRoomSocket, FakeRoomSocket } from "./helpers/fakeRoomSocket.js";
import type { Scene } from "../src/types/index.js";
import { bytesToHex } from "@alhalte/pantry";

const cellar = vi.hoisted(() => ({
  uploadTin: vi.fn(async (_bytes: Uint8Array, options?: any) => ({
    tinId: options?.tinId ?? "c".repeat(64),
    uploaded: true,
    bytes: 123,
  })),
}));

vi.mock("../src/utils/cellarTransfer.js", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../src/utils/cellarTransfer.js")>();
  return {
    ...actual,
    uploadTin: cellar.uploadTin,
  };
});

const ROOM_KEY_A = new Uint8Array(32).fill(1);
const ROOM_KEY_A_HEX = bytesToHex(ROOM_KEY_A).toLowerCase();

const ROOM_KEY_B = new Uint8Array(32).fill(2);
const ROOM_KEY_B_HEX = bytesToHex(ROOM_KEY_B).toLowerCase();

const TIN_ROOM_A = "a".repeat(64);

class FakeAudioElement implements AudioElementLike {
  src = "";
  volume = 1;
  paused = true;
  play = vi.fn(async () => {
    this.paused = false;
  });
  pause = vi.fn(() => {
    this.paused = true;
  });
}

function settle(ms = 20): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function makeScene(overrides: Partial<Scene> = {}): Scene {
  const juices = createDefaultJuices();
  juices.bgmSlots = [
    {
      slot: 1,
      tinId: "0".repeat(64),
      mimeType: "audio/ogg",
      volume: 0.8,
      isPlaying: false,
    },
  ];
  return {
    id: "/",
    name: "シーン1",
    juices,
    viewTransform: { x: 0, y: 0, scale: 1 },
    members: [],
    ...overrides,
  };
}

describe("Issue #298 - Cross-Room BGM & RoomKey integrity", () => {
  beforeEach(() => {
    clearAssets();
    localStorage.clear();
    cellar.uploadTin.mockClear();
  });

  describe("uploadSceneBgm", () => {
    it("reuses existing tinId when asset is already encrypted with current room key", async () => {
      const result = await uploadSceneBgm({
        roomKey: ROOM_KEY_A,
        asset: {
          tinId: TIN_ROOM_A,
          roomKeyHex: ROOM_KEY_A_HEX,
          mimeType: "audio/ogg",
          name: "track.ogg",
        },
      });
      expect(result.tinId).toBe(TIN_ROOM_A);
      expect(result.mimeType).toBe("audio/ogg");
      expect(result.name).toBe("track.ogg");
      expect(cellar.uploadTin).not.toHaveBeenCalled();
    });

    it("re-encodes audio bytes with current roomKey when asset was uploaded in another room", async () => {
      const dummyDataUrl = "data:audio/ogg;base64," + btoa("dummy-audio-bytes");
      const result = await uploadSceneBgm({
        roomKey: ROOM_KEY_B,
        dataUrl: dummyDataUrl,
        asset: {
          tinId: TIN_ROOM_A,
          roomKeyHex: ROOM_KEY_A_HEX,
          dataUrl: dummyDataUrl,
          mimeType: "audio/ogg",
          name: "cross-room.ogg",
        },
      });

      // The new tinId is generated for Room B and differs from Room A
      expect(result.tinId).not.toBe(TIN_ROOM_A);
      expect(result.tinId).toHaveLength(64);
      expect(result.mimeType).toBe("audio/ogg");
      expect(result.name).toBe("cross-room.ogg");
      expect(cellar.uploadTin).toHaveBeenCalledTimes(1);
    });

    it("throws when roomKey is missing or invalid", async () => {
      await expect(
        uploadSceneBgm({
          roomKey: null,
          asset: {
            tinId: TIN_ROOM_A,
            name: "track.ogg",
          },
        }),
      ).rejects.toThrow("room key is missing");
    });
  });

  describe("SceneSettingsTab BGM selection across rooms", () => {
    it("sets personal audio from Room A as BGM in Room B and plays without polyval error", async () => {
      const elements: FakeAudioElement[] = [];
      const download = vi.fn(async (tinId: string, roomKey: Uint8Array) => {
        // If someone attempts to decrypt TIN_ROOM_A with ROOM_KEY_B, simulate invalid polyval tag
        if (tinId === TIN_ROOM_A && bytesToHex(roomKey) === ROOM_KEY_B_HEX) {
          throw new Error("invalid polyval tag");
        }
        return new Uint8Array([1, 2, 3, 4]);
      });

      const audioManager = new AudioManager({
        createElement: () => {
          const el = new FakeAudioElement();
          elements.push(el);
          return el;
        },
        download,
        createObjectUrl: () => "blob:audio/test",
        revokeObjectUrl: () => {},
      });

      // User previously uploaded a personal sound in Room A
      const personalAsset = addAsset({
        id: "asset-1",
        name: "town.ogg",
        scope: "personal",
        mediaType: "audio",
        dataUrl: "data:audio/ogg;base64," + btoa("town-audio-payload"),
        mimeType: "audio/ogg",
        tinId: TIN_ROOM_A,
        roomKeyHex: ROOM_KEY_A_HEX,
      });

      const socket = new FakeRoomSocket();
      const scene = makeScene();
      const target = document.createElement("div");
      document.body.appendChild(target);

      let pickerOptions: any = null;
      const instance = mount(SceneSettingsTab, {
        target,
        props: {
          currentScene: scene,
          allScenes: [scene],
          role: "admin",
          roomSocket: asRoomSocket(socket),
          roomKey: ROOM_KEY_B, // We are now in Room B!
          audioManager,
          onRequestAssetPicker: (opts) => {
            pickerOptions = opts;
          },
        },
      });
      await settle();

      // Open BGM picker for slot 1
      const selectBtn = target.querySelector<HTMLButtonElement>('[data-testid="bgm-select-btn-1"]');
      expect(selectBtn).toBeTruthy();
      selectBtn!.click();
      await settle();

      expect(pickerOptions).toBeTruthy();
      // Select the personal asset from Room A
      pickerOptions.onSelect(personalAsset.dataUrl, personalAsset);
      await settle(50);

      // Verify no error is displayed
      expect(target.querySelector('[data-testid="bgm-error-1"]')).toBeNull();

      // Verify state update was sent to socket for Room B with a new tinId
      const bgmUpdate = socket.requestUpdateStateCalls.find((c) => c.key === "std::bgm");
      expect(bgmUpdate).toBeTruthy();
      const val = bgmUpdate!.value as any;
      expect(val.tinId).not.toBe(TIN_ROOM_A);
      expect(val.tinId).toHaveLength(64);
      expect(val.name).toBe("town.ogg");

      // Verify audio download was called with the new tinId and ROOM_KEY_B
      expect(download).toHaveBeenCalledWith(val.tinId, ROOM_KEY_B);
      expect(elements).toHaveLength(1);
      expect(elements[0].play).toHaveBeenCalled();

      // Verify localStorage was updated with the new roomKeyHex for Room B
      const updatedStored = loadAssets().find((a) => a.id === "asset-1");
      expect(updatedStored?.roomKeyHex).toBe(ROOM_KEY_B_HEX);
      expect(updatedStored?.tinId).toBe(val.tinId);

      unmount(instance);
      target.remove();
    });
  });

  describe("URL Fragment & Room Key persistence", () => {
    it("preserves URL hash fragment when updating recent room without fragment", () => {
      const urlWithKey = "https://alhalte.example/rooms/0123456789abcdef#" + ROOM_KEY_A_HEX;
      saveRecentRoom({
        roomId: "0123456789abcdef",
        roomName: "Test Room",
        url: urlWithKey,
      });

      // Update visitedAt and URL without fragment
      saveRecentRoom({
        roomId: "0123456789abcdef",
        url: "https://alhalte.example/rooms/0123456789abcdef",
      });

      const rooms = getRecentRooms();
      expect(rooms[0].url).toContain("#" + ROOM_KEY_A_HEX);
    });

    it("preserves URL hash fragment in saveVisitedRoom", () => {
      const urlWithKey = "https://alhalte.example/rooms/fedcba9876543210#" + ROOM_KEY_B_HEX;
      saveVisitedRoom({
        id: "fedcba9876543210",
        name: "Guild",
        url: urlWithKey,
        isAdmin: false,
        lastVisited: Date.now(),
      });

      saveVisitedRoom({
        id: "fedcba9876543210",
        name: "Guild Updated",
        url: "https://alhalte.example/rooms/fedcba9876543210",
        isAdmin: false,
        lastVisited: Date.now(),
      });

      const visited = getVisitedRooms();
      expect(visited[0].url).toContain("#" + ROOM_KEY_B_HEX);
    });

    it("restores URL hash fragment in resolveRoomFromLocation when reloading without fragment", () => {
      const VALID_ID = "1122334455667788";
      const urlWithKey = "https://alhalte.example/rooms/" + VALID_ID + "#" + ROOM_KEY_A_HEX;
      saveVisitedRoom({
        id: VALID_ID,
        name: "Tavern",
        url: urlWithKey,
        isAdmin: false,
        lastVisited: Date.now(),
      });

      // Simulate browser reload at bare URL without hash
      const resolved = resolveRoomFromLocation({
        href: "https://alhalte.example/rooms/" + VALID_ID,
      });

      expect(resolved).toBeTruthy();
      expect(resolved!.url).toContain("#" + ROOM_KEY_A_HEX);
    });
  });
});
