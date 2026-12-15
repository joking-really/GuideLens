import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  CompanionSprite,
  resolveCompanionPixelSize,
} from "../companions/CompanionSprite";
import { ExplainAnnotationLayer } from "../components/ExplainAnnotationLayer";
import { ResponseBlock } from "../components/ResponseBlock";
import { BrainsAgentsTab } from "../hub/BrainsAgentsTab";
import { SidekickTab } from "../hub/SidekickTab";
import {
  THINKING_BEAT_PHRASES,
  TinyVocaClient,
  trimSilenceFloat32,
} from "../lib/tinyVocaClient";
import {
  DEFAULT_SETTINGS,
  type AnnotationScene,
  type ResolvedStep,
  type SidekickItemDto,
} from "../types";

const tauriMocks = vi.hoisted(() => {
  const invoke = vi.fn();
  const listen = vi.fn(async () => () => {});
  return { invoke, listen };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: tauriMocks.invoke,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: tauriMocks.listen,
}));

describe("GuideLens v3.0 Sidekick & Multimodal Upgrades", () => {
  beforeEach(() => {
    tauriMocks.invoke.mockReset();
    tauriMocks.listen.mockClear();
  });

  it("trims silence from audio frames and caches TinyVoca thinking beats", async () => {
    const raw = new Float32Array([0, 0.001, -0.002, 0.4, -0.5, 0.25, 0.001, 0]);
    const trimmed = trimSilenceFloat32(raw, 0.01);
    expect(Array.from(trimmed).map((v) => Number(v.toFixed(2)))).toEqual([
      0.4, -0.5, 0.25,
    ]);
    expect(trimSilenceFloat32(new Float32Array([0, 0.001]), 0.01)).toHaveLength(0);
    expect(THINKING_BEAT_PHRASES.length).toBeGreaterThanOrEqual(3);

    const client = new TinyVocaClient();
    const internal = client as unknown as {
      speakInternal: (...args: unknown[]) => Promise<unknown>;
      playFallbackClip: (audio: Float32Array, sr: number) => boolean;
      ensurePlayer: () => void;
    };
    const speakSpy = vi
      .spyOn(internal, "speakInternal")
      .mockResolvedValue({
        cancelled: false,
        audio: new Float32Array([0, 0.2, -0.35, 0.001]),
        sampleRate: 24000,
        durationSec: 0.2,
        workSec: 0.02,
        realtimeFactor: 10,
        phonemes: [],
      });
    const fallbackSpy = vi
      .spyOn(internal, "playFallbackClip")
      .mockReturnValue(true);
    vi.spyOn(internal, "ensurePlayer").mockImplementation(() => {});

    expect(client.getThinkingBeatCacheSize()).toBe(0);
    const firstOk = await client.playThinkingBeat({
      voice: "F2",
      phrase: "Looking at your screen...",
    });
    expect(firstOk).toBe(true);
    expect(speakSpy).toHaveBeenCalledTimes(1);
    expect(client.getThinkingBeatCacheSize()).toBe(1);

    const secondOk = await client.playThinkingBeat({
      voice: "F2",
      phrase: "Looking at your screen...",
    });
    expect(secondOk).toBe(true);
    expect(speakSpy).toHaveBeenCalledTimes(1);
    expect(fallbackSpy).toHaveBeenCalledTimes(1);

    // stop() cancels any in-flight beat synthesis before resolution
    let resolveDelayed!: (v: unknown) => void;
    speakSpy.mockImplementationOnce(
      () =>
        new Promise((res) => {
          resolveDelayed = res;
        }),
    );
    const pendingBeat = client.playThinkingBeat({
      voice: "M2",
      phrase: "Checking controls...",
    });
    client.stop();
    resolveDelayed({
      cancelled: false,
      audio: new Float32Array([0.3, -0.3]),
      sampleRate: 24000,
      durationSec: 0.1,
      workSec: 0.01,
      realtimeFactor: 10,
      phonemes: [],
    });
    expect(await pendingBeat).toBe(false);
    expect(client.getThinkingBeatCacheSize()).toBe(1);
    client.clearThinkingBeatCache();
    expect(client.getThinkingBeatCacheSize()).toBe(0);
  });

  it("renders ExplainAnnotationLayer marks, flow cards, and interactive quiz answers", () => {
    const scene: AnnotationScene = {
      title: "HTTP Request Flow",
      dim_background: true,
      marks: [
        {
          id: "m1",
          kind: "box",
          rect: [100, 100, 200, 80],
          label: "Gateway",
          tone: "sky",
        },
        {
          id: "m2",
          kind: "arrow",
          from: [300, 140],
          to: [500, 140],
          tone: "emerald",
        },
      ],
      cards: [
        {
          id: "flow-1",
          kind: "flow",
          title: "Pipeline",
          nodes: [
            { id: "n1", text: "Client" },
            { id: "n2", text: "Router" },
          ],
        },
        {
          id: "quiz-1",
          kind: "quiz",
          title: "Quick Check",
          questions: [
            {
              text: "Which status confirms creation?",
              options: ["200", "201", "404"],
              answer: "201",
              explain: "Created resource",
            },
          ],
        },
      ],
    };

    const onClose = vi.fn();
    render(
      <ExplainAnnotationLayer
        scene={scene}
        viewport={{ w: 1280, h: 720 }}
        onClose={onClose}
      />,
    );

    expect(screen.getByTestId("explain-annotation-layer")).toBeInTheDocument();
    expect(screen.getByText("HTTP Request Flow")).toBeInTheDocument();
    expect(screen.getByTestId("explain-card-flow-1")).toHaveTextContent(
      "Client",
    );
    expect(screen.getByTestId("explain-card-quiz-1")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "201" }));
    expect(screen.getByText(/Correct!/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "404" }));
    expect(screen.getByText(/Answer: 201/)).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss annotations" }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("renders Pulse Gyro Orb and resolves companion sizes cleanly", () => {
    expect(resolveCompanionPixelSize(undefined, "default")).toBe(64);
    expect(resolveCompanionPixelSize(undefined, "compact")).toBe(44);
    expect(resolveCompanionPixelSize(undefined, "cursor")).toBe(32);

    const { rerender } = render(
      <CompanionSprite
        companionId="pulse_orb"
        companionSize="compact"
        audioLevel={0.6}
      />,
    );
    let sprite = screen.getByTestId("companion-sprite");
    expect(sprite).toHaveAttribute("data-companion", "pulse_orb");
    expect(sprite).toHaveStyle({ width: "44px", height: "44px" });

    rerender(
      <CompanionSprite companionId="pulse_orb" companionSize="cursor" />,
    );
    sprite = screen.getByTestId("companion-sprite");
    expect(sprite).toHaveStyle({ width: "32px", height: "32px" });
  });

  it("renders SidekickTab briefing, focus mode, open reminders, and Safe Hands toggle", async () => {
    const sampleItem: SidekickItemDto = {
      id: "rem-1",
      kind: "reminder",
      title: "Send Q4 summary to Alex",
      notes: null,
      status: "open",
      due_at: null,
      repeat_rule: null,
      snoozed_until: null,
      priority: 1,
      source: "user",
      created_at: 1000,
      updated_at: 1000,
      completed_at: null,
      last_reminded_at: null,
    };

    tauriMocks.invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "sidekick_get_briefing":
          return {
            day_key: "2026-12-13",
            greeting: "Good morning",
            overdue_items: [],
            today_items: [sampleItem],
            recent_projects: ["GuideLens"],
            recent_meetings: [],
            active_focus: null,
            spoken_summary: "1 reminder scheduled today.",
            generated_at: 1000,
          };
        case "sidekick_list_items":
          return [sampleItem];
        case "sidekick_list_facts":
          return [];
        case "sidekick_list_routines":
          return [];
        case "sidekick_get_focus":
          return null;
        case "get_hands_protected_apps":
          return ["1password.exe", "powershell.exe"];
        case "sidekick_start_focus":
          return {
            id: "foc-1",
            task: "Ship v3.0",
            planned_minutes: 25,
            started_at: 1000,
            ends_at: 2500,
            ended_at: null,
            status: "active",
            drift_count: 0,
            nudges_sent: 0,
          };
        case "sidekick_stop_focus":
          return null;
        default:
          return null;
      }
    });

    const onUpdateSettings = vi.fn(async () => {});
    render(
      <SidekickTab
        settings={{ ...DEFAULT_SETTINGS, hands_enabled: false }}
        onUpdateSettings={onUpdateSettings}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("sidekick-briefing-summary")).toHaveTextContent(
        "1 reminder scheduled today.",
      );
    });
    expect(screen.getByTestId("sidekick-item-rem-1")).toHaveTextContent(
      "Send Q4 summary to Alex",
    );

    fireEvent.click(screen.getByTestId("sidekick-start-focus-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("sidekick-stop-focus-btn")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByTestId("hands-enabled-toggle"));
    expect(onUpdateSettings).toHaveBeenCalledWith({ hands_enabled: true });
  });

  it("shows Sidekick badge and enforces Safe Hands confirmation flow on risky steps", async () => {
    const step: ResolvedStep = {
      step_number: 1,
      instruction_line: "Click Delete Account button",
      target_name: "Delete Account",
      control_type: "Button",
      confidence: 0.92,
      action_kind: "click",
      rect_px: { x: 100, y: 120, w: 90, h: 32 },
      source: "uia",
    };

    tauriMocks.invoke
      .mockResolvedValueOnce({
        status: "needs_confirmation",
        reason: "Action matches destructive keyword 'delete'. Confirm first.",
        target_label: "Delete Account",
        risk_kind: "destructive",
      })
      .mockResolvedValueOnce({
        status: "executed",
        method: "uia_invoke",
        detail: "Invoked 'Delete Account'",
      });

    render(
      <ResponseBlock
        loading={false}
        brainStatus={null}
        error={null}
        mode="guide"
        step={step}
        stepIndex={0}
        totalSteps={1}
        magnify={false}
        highContrast={false}
        resolutionTier="tier0_sidekick"
        handsEnabled={true}
        onToggleMagnify={() => {}}
        onNextStep={() => {}}
        onClose={() => {}}
        onFallback={() => {}}
      />,
    );

    expect(screen.getByTestId("resolution-tier-badge")).toHaveTextContent(
      "Sidekick · 0 tokens",
    );

    fireEvent.click(screen.getByTestId("run-step-hands-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("hands-action-banner")).toHaveTextContent(
        "destructive",
      );
    });
    expect(screen.getByTestId("hands-confirm-btn")).toHaveTextContent(
      "Approve & Run",
    );

    fireEvent.click(screen.getByTestId("hands-confirm-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("hands-action-banner")).toHaveTextContent(
        "Invoked 'Delete Account'",
      );
    });
    expect(tauriMocks.invoke).toHaveBeenNthCalledWith(
      2,
      "execute_step_action",
      expect.objectContaining({
        request: expect.objectContaining({ confirmed: true }),
      }),
    );
  });

  it("renders Built-in Cactus Vision in BrainsAgentsTab and triggers cactus_install", async () => {
    tauriMocks.invoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "get_brain_cooldowns":
          return [];
        case "cactus_status":
          return {
            installed: false,
            dll_exists: false,
            mirage_exists: false,
            needle_exists: false,
            loaded_models_mask: 0,
            mirage_bytes: 0,
            needle_bytes: 0,
            install_dir: "C:\\Users\\mit\\AppData\\Local\\GuideLens\\cactus",
            version: "4.2.2",
            model_id: "cactus:mirage",
          };
        case "cactus_install":
          return {
            installed: true,
            dll_exists: true,
            mirage_exists: true,
            needle_exists: true,
            loaded_models_mask: 5,
            mirage_bytes: 21611043,
            needle_bytes: 35335380,
            install_dir: "C:\\Users\\mit\\AppData\\Local\\GuideLens\\cactus",
            version: "4.2.2",
            model_id: "cactus:mirage",
          };
        default:
          return null;
      }
    });

    const onUpdateSettings = vi.fn(async () => {});
    render(
      <BrainsAgentsTab
        settings={{ ...DEFAULT_SETTINGS, local_vision_backend: "cactus" }}
        onUpdateSettings={onUpdateSettings}
        configuredProviders={[]}
        onConfiguredProvidersChange={() => {}}
        ollamaInfo={{ running: false, models: [], install_url: "https://ollama.com/download" }}
        onOllamaInfoChange={() => {}}
        pullProgress={null}
        onPullProgressChange={() => {}}
        detectedAgents={[]}
      />,
    );

    fireEvent.click(screen.getByTestId("brains-subtab-local"));
    expect(screen.getByTestId("cactus-builtin-card")).toBeInTheDocument();
    expect(screen.getByTestId("local-vision-backend-select")).toHaveValue("cactus");

    fireEvent.change(screen.getByTestId("local-vision-backend-select"), {
      target: { value: "ollama" },
    });
    expect(onUpdateSettings).toHaveBeenCalledWith({
      local_vision_backend: "ollama",
    });

    fireEvent.click(screen.getByTestId("cactus-install-btn"));
    await waitFor(() => {
      expect(tauriMocks.invoke).toHaveBeenCalledWith("cactus_install", {
        includeNeedle: true,
        include_needle: true,
      });
    });
  });
});
