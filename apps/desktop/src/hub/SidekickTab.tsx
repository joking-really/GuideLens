import React, { useCallback, useEffect, useState } from "react";
import {
  getHandsProtectedApps,
  onSidekickFocusEvent,
  onSidekickRoutineRan,
  sidekickAddFact,
  sidekickAddRoutine,
  sidekickCompleteItem,
  sidekickDeleteFact,
  sidekickDeleteItem,
  sidekickDeleteRoutine,
  sidekickGetBriefing,
  sidekickGetFocus,
  sidekickListFacts,
  sidekickListItems,
  sidekickListRoutines,
  sidekickRunRoutineNow,
  sidekickSnoozeItem,
  sidekickStartFocus,
  sidekickStopFocus,
  sidekickTogglePinFact,
  sidekickToggleRoutine,
  sidekickUpsertItem,
} from "../lib/ipc";
import type {
  FocusSessionDto,
  MorningBriefingDto,
  Settings,
  SidekickFactDto,
  SidekickItemDto,
  SidekickRoutineDto,
} from "../types";

export interface SidekickTabProps {
  settings: Settings;
  onUpdateSettings: (patch: Partial<Settings>) => Promise<void> | void;
}

export const SidekickTab: React.FC<SidekickTabProps> = ({
  settings,
  onUpdateSettings,
}) => {
  const [briefing, setBriefing] = useState<MorningBriefingDto | null>(null);
  const [items, setItems] = useState<SidekickItemDto[]>([]);
  const [facts, setFacts] = useState<SidekickFactDto[]>([]);
  const [routines, setRoutines] = useState<SidekickRoutineDto[]>([]);
  const [focus, setFocus] = useState<FocusSessionDto | null>(null);
  const [protectedApps, setProtectedApps] = useState<string[]>([]);

  const [newItemTitle, setNewItemTitle] = useState("");
  const [newItemDue, setNewItemDue] = useState("");
  const [newItemKind, setNewItemKind] = useState<"reminder" | "commitment">(
    "reminder",
  );
  const [focusTask, setFocusTask] = useState("");
  const [focusMins, setFocusMins] = useState(25);
  const [distractionInput, setDistractionInput] = useState("");

  const [newFactText, setNewFactText] = useState("");
  const [newFactCategory, setNewFactCategory] = useState("preference");

  const [routineTitle, setRoutineTitle] = useState("");
  const [routinePrompt, setRoutinePrompt] = useState("Daily Morning Briefing");
  const [routineRule, setRoutineRule] = useState("daily");

  const loadAll = useCallback(async () => {
    const [b, its, fcs, rts, foc, prot] = await Promise.all([
      sidekickGetBriefing().catch(() => null),
      sidekickListItems(null).catch(() => []),
      sidekickListFacts().catch(() => []),
      sidekickListRoutines().catch(() => []),
      sidekickGetFocus().catch(() => null),
      getHandsProtectedApps().catch(() => []),
    ]);
    if (b) setBriefing(b);
    setItems(Array.isArray(its) ? its : []);
    setFacts(Array.isArray(fcs) ? fcs : []);
    setRoutines(Array.isArray(rts) ? rts : []);
    setFocus(foc && foc.status === "active" ? foc : null);
    setProtectedApps(Array.isArray(prot) ? prot : []);
  }, []);

  useEffect(() => {
    void loadAll();
    const unlistenFocus = onSidekickFocusEvent((s) => {
      setFocus(s.status === "active" ? s : null);
    });
    const unlistenRoutine = onSidekickRoutineRan((rt) => {
      setRoutines((prev) => prev.map((r) => (r.id === rt.id ? rt : r)));
    });
    return () => {
      unlistenFocus.then((fn) => fn()).catch(() => {});
      unlistenRoutine.then((fn) => fn()).catch(() => {});
    };
  }, [loadAll]);

  const handleAddItem = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = newItemTitle.trim();
    if (!clean) return;
    const item = await sidekickUpsertItem({
      kind: newItemKind,
      title: clean,
      dueExpr: newItemDue.trim() || null,
    });
    setItems((prev) => [item, ...prev.filter((i) => i.id !== item.id)]);
    setNewItemTitle("");
    setNewItemDue("");
  };

  const handleAddFact = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = newFactText.trim();
    if (!clean) return;
    const f = await sidekickAddFact(clean, newFactCategory, false);
    setFacts((prev) => [f, ...prev]);
    setNewFactText("");
  };

  const handleAddRoutine = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanTitle = routineTitle.trim();
    if (!cleanTitle) return;
    const rt = await sidekickAddRoutine({
      title: cleanTitle,
      kind: "brief",
      promptOrTarget: routinePrompt.trim() || cleanTitle,
      repeatRule: routineRule,
    });
    setRoutines((prev) => [rt, ...prev]);
    setRoutineTitle("");
  };

  const openItems = items.filter((i) => i.status === "open");
  const distractions = settings.focus_distractions ?? [];

  return (
    <div data-testid="sidekick-tab" className="space-y-5">
      {/* Morning Briefing */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-2">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
              Morning Briefing
            </h3>
            <p className="text-[11.5px] text-[#A1A1AA]">
              {briefing?.greeting ?? "Your daily personal briefing & Screen Day highlights."}
            </p>
          </div>
          <button
            type="button"
            onClick={() => void sidekickGetBriefing().then((b) => b && setBriefing(b))}
            className="px-2.5 py-1 rounded-lg bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] text-[11.5px] text-[#F4F4F5]"
          >
            Refresh
          </button>
        </div>
        {briefing && (
          <div className="space-y-2 pt-1">
            <p
              data-testid="sidekick-briefing-summary"
              className="text-[12px] text-[#E4E4E7]"
            >
              {briefing.spoken_summary}
            </p>
            <div className="flex flex-wrap gap-2 text-[11px] text-[#A1A1AA]">
              <span>Overdue: {briefing.overdue_items.length}</span>
              <span>Today: {briefing.today_items.length}</span>
              {briefing.recent_projects.length > 0 && (
                <span>Projects: {briefing.recent_projects.join(", ")}</span>
              )}
            </div>
          </div>
        )}
      </section>

      {/* Focus Mode */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-3">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
              Focus Mode
            </h3>
            <p className="text-[11.5px] text-[#A1A1AA]">
              Timed work sessions with gentle drift nudges when distracting apps take focus.
            </p>
          </div>
          {focus && (
            <button
              type="button"
              data-testid="sidekick-stop-focus-btn"
              onClick={() => void sidekickStopFocus().then(() => setFocus(null))}
              className="px-3 py-1 rounded-lg bg-rose-500/20 border border-rose-400/40 text-rose-200 text-[11.5px] font-medium"
            >
              Stop ({focus.task})
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <input
            type="text"
            value={focusTask}
            onChange={(e) => setFocusTask(e.target.value)}
            placeholder="What are you focusing on?"
            className="flex-1 min-w-[200px] px-3 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          {[25, 45, 60].map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setFocusMins(m)}
              className={`px-2.5 py-1.5 rounded-lg border text-[11.5px] ${
                focusMins === m
                  ? "bg-sky-500/20 border-sky-400/50 text-sky-200"
                  : "bg-white/[0.04] border-white/[0.1] text-[#A1A1AA]"
              }`}
            >
              {m}m
            </button>
          ))}
          <button
            type="button"
            data-testid="sidekick-start-focus-btn"
            onClick={() =>
              void sidekickStartFocus(
                focusMins,
                focusTask.trim() || "Deep work block",
              ).then((s) => {
                setFocus(s);
                setFocusTask("");
              })
            }
            className="px-3 py-1.5 rounded-lg bg-[#E4E4E7] text-[#09090B] text-[12px] font-semibold hover:bg-white"
          >
            Start Focus
          </button>
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center gap-2">
            <input
              type="text"
              value={distractionInput}
              onChange={(e) => setDistractionInput(e.target.value)}
              placeholder="Add distraction site or exe (e.g. reddit.com)"
              className="flex-1 px-2.5 py-1 rounded-lg bg-[#09090B] border border-white/[0.1] text-[11.5px] text-[#F4F4F5]"
            />
            <button
              type="button"
              onClick={() => {
                const clean = distractionInput.trim();
                if (!clean || distractions.includes(clean)) return;
                void onUpdateSettings({
                  focus_distractions: [...distractions, clean],
                });
                setDistractionInput("");
              }}
              className="px-2.5 py-1 rounded-lg bg-white/[0.06] border border-white/[0.1] text-[11px] text-[#F4F4F5]"
            >
              Add Pattern
            </button>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {distractions.map((d) => (
              <span
                key={d}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-white/[0.04] border border-white/[0.08] text-[10.5px] text-[#A1A1AA]"
              >
                {d}
                <button
                  type="button"
                  onClick={() =>
                    void onUpdateSettings({
                      focus_distractions: distractions.filter((x) => x !== d),
                    })
                  }
                  aria-label={`Remove ${d}`}
                  className="hover:text-white"
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        </div>
      </section>

      {/* Commitments & Reminders */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-3">
        <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
          Commitments & Reminders ({openItems.length} open)
        </h3>
        <form onSubmit={handleAddItem} className="flex flex-wrap gap-2">
          <select
            value={newItemKind}
            onChange={(e) =>
              setNewItemKind(e.target.value as "reminder" | "commitment")
            }
            className="px-2 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          >
            <option value="reminder">Reminder</option>
            <option value="commitment">Commitment</option>
          </select>
          <input
            type="text"
            value={newItemTitle}
            onChange={(e) => setNewItemTitle(e.target.value)}
            placeholder="e.g. Send Q4 summary to Alex"
            className="flex-1 min-w-[180px] px-3 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          <input
            type="text"
            value={newItemDue}
            onChange={(e) => setNewItemDue(e.target.value)}
            placeholder="Due (e.g. in 30m, tomorrow 9am)"
            className="w-44 px-2.5 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          <button
            type="submit"
            className="px-3 py-1.5 rounded-lg bg-[#E4E4E7] text-[#09090B] text-[12px] font-semibold hover:bg-white"
          >
            Add
          </button>
        </form>

        <div className="space-y-1.5">
          {openItems.length === 0 ? (
            <p className="text-[11.5px] text-[#71717A]">
              No open reminders or commitments yet. Say “Remind me to…” in the floating bar anytime.
            </p>
          ) : (
            openItems.map((it) => (
              <div
                key={it.id}
                data-testid={`sidekick-item-${it.id}`}
                className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-[#09090B]/60 border border-white/[0.06]"
              >
                <div className="min-w-0">
                  <div className="text-[12px] text-[#F4F4F5] truncate">
                    <span className="text-[10px] uppercase tracking-wider text-sky-300 mr-1.5">
                      {it.kind}
                    </span>
                    {it.title}
                  </div>
                  {it.due_at && (
                    <div className="text-[10.5px] text-[#71717A]">
                      Due {new Date(it.due_at * 1000).toLocaleString()}
                    </div>
                  )}
                </div>
                <div className="flex items-center gap-1.5 shrink-0 text-[11px]">
                  <button
                    type="button"
                    onClick={() =>
                      void sidekickCompleteItem(it.id).then((updated) =>
                        setItems((prev) =>
                          prev
                            .map((x) => (x.id === it.id && updated ? updated : x))
                            .filter((x) => x.status === "open"),
                        ),
                      )
                    }
                    className="px-2 py-0.5 rounded bg-emerald-500/20 border border-emerald-400/35 text-emerald-200"
                  >
                    Done
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void sidekickSnoozeItem(it.id, 10).then((updated) => {
                        if (updated) {
                          setItems((prev) =>
                            prev.map((x) => (x.id === it.id ? updated : x)),
                          );
                        }
                      })
                    }
                    className="px-2 py-0.5 rounded bg-white/[0.06] text-[#D4D4D8]"
                  >
                    +10m
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void sidekickDeleteItem(it.id).then(() =>
                        setItems((prev) => prev.filter((x) => x.id !== it.id)),
                      )
                    }
                    className="px-2 py-0.5 rounded bg-white/[0.04] text-[#71717A] hover:text-rose-300"
                  >
                    Delete
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>

      {/* Personal Memory Facts */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-3">
        <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
          Personal Memory Facts ({facts.length})
        </h3>
        <form onSubmit={handleAddFact} className="flex flex-wrap gap-2">
          <select
            value={newFactCategory}
            onChange={(e) => setNewFactCategory(e.target.value)}
            className="px-2 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          >
            <option value="preference">Preference</option>
            <option value="workflow">Workflow</option>
            <option value="project">Project</option>
            <option value="general">General</option>
          </select>
          <input
            type="text"
            value={newFactText}
            onChange={(e) => setNewFactText(e.target.value)}
            placeholder="e.g. Prefer Rust tests over mocks; standup is at 10am"
            className="flex-1 min-w-[200px] px-3 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          <button
            type="submit"
            className="px-3 py-1.5 rounded-lg bg-[#E4E4E7] text-[#09090B] text-[12px] font-semibold hover:bg-white"
          >
            Remember
          </button>
        </form>
        <div className="space-y-1.5">
          {facts.map((f) => (
            <div
              key={f.id}
              className="flex items-center justify-between gap-2 px-3 py-1.5 rounded-lg bg-[#09090B]/60 border border-white/[0.06]"
            >
              <div className="text-[12px] text-[#E4E4E7] truncate">
                <span className="text-[10px] uppercase text-[#A1A1AA] mr-1.5">
                  [{f.category}]
                </span>
                {f.content}
              </div>
              <div className="flex items-center gap-1.5 shrink-0 text-[11px]">
                <button
                  type="button"
                  onClick={() =>
                    void sidekickTogglePinFact(f.id).then((updated) => {
                      if (updated) {
                        setFacts((prev) =>
                          prev.map((x) => (x.id === f.id ? updated : x)),
                        );
                      }
                    })
                  }
                  className={`px-2 py-0.5 rounded border ${
                    f.pinned
                      ? "bg-amber-500/20 border-amber-400/40 text-amber-200"
                      : "bg-white/[0.04] border-white/[0.08] text-[#A1A1AA]"
                  }`}
                >
                  {f.pinned ? "Pinned" : "Pin"}
                </button>
                <button
                  type="button"
                  onClick={() =>
                    void sidekickDeleteFact(f.id).then(() =>
                      setFacts((prev) => prev.filter((x) => x.id !== f.id)),
                    )
                  }
                  className="px-2 py-0.5 rounded bg-white/[0.04] text-[#71717A] hover:text-rose-300"
                >
                  Delete
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>

      {/* Scheduled Routines */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-3">
        <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
          Scheduled Routines ({routines.length})
        </h3>
        <form onSubmit={handleAddRoutine} className="flex flex-wrap gap-2">
          <input
            type="text"
            value={routineTitle}
            onChange={(e) => setRoutineTitle(e.target.value)}
            placeholder="Routine name (e.g. Morning Briefing)"
            className="flex-1 min-w-[160px] px-3 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          <input
            type="text"
            value={routinePrompt}
            onChange={(e) => setRoutinePrompt(e.target.value)}
            placeholder="Target or prompt"
            className="flex-1 min-w-[160px] px-3 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          />
          <select
            value={routineRule}
            onChange={(e) => setRoutineRule(e.target.value)}
            className="px-2 py-1.5 rounded-lg bg-[#09090B] border border-white/[0.1] text-[12px] text-[#F4F4F5]"
          >
            <option value="daily">Daily</option>
            <option value="weekdays">Weekdays</option>
            <option value="weekly">Weekly</option>
          </select>
          <button
            type="submit"
            className="px-3 py-1.5 rounded-lg bg-[#E4E4E7] text-[#09090B] text-[12px] font-semibold hover:bg-white"
          >
            Add Routine
          </button>
        </form>
        <div className="space-y-1.5">
          {routines.map((rt) => (
            <div
              key={rt.id}
              className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-[#09090B]/60 border border-white/[0.06]"
            >
              <div className="min-w-0">
                <div className="text-[12px] text-[#F4F4F5] truncate">
                  {rt.title}{" "}
                  <span className="text-[10.5px] text-[#71717A]">
                    ({rt.repeat_rule} · {rt.run_count} runs)
                  </span>
                </div>
                {rt.last_result && (
                  <div className="text-[11px] text-[#A1A1AA] truncate">
                    {rt.last_result}
                  </div>
                )}
              </div>
              <div className="flex items-center gap-1.5 shrink-0 text-[11px]">
                <button
                  type="button"
                  onClick={() =>
                    void sidekickRunRoutineNow(rt.id).then((updated) => {
                      if (updated) {
                        setRoutines((prev) =>
                          prev.map((x) => (x.id === rt.id ? updated : x)),
                        );
                      }
                    })
                  }
                  className="px-2 py-0.5 rounded bg-sky-500/20 border border-sky-400/35 text-sky-200"
                >
                  Run Now
                </button>
                <button
                  type="button"
                  onClick={() =>
                    void sidekickToggleRoutine(rt.id, !rt.paused).then((updated) => {
                      if (updated) {
                        setRoutines((prev) =>
                          prev.map((x) => (x.id === rt.id ? updated : x)),
                        );
                      }
                    })
                  }
                  className="px-2 py-0.5 rounded bg-white/[0.06] text-[#D4D4D8]"
                >
                  {rt.paused ? "Resume" : "Pause"}
                </button>
                <button
                  type="button"
                  onClick={() =>
                    void sidekickDeleteRoutine(rt.id).then(() =>
                      setRoutines((prev) => prev.filter((x) => x.id !== rt.id)),
                    )
                  }
                  className="px-2 py-0.5 rounded bg-white/[0.04] text-[#71717A] hover:text-rose-300"
                >
                  Delete
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>

      {/* Safe Opt-In Hands */}
      <section className="p-4 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-2.5">
        <div className="flex items-center justify-between gap-4">
          <div>
            <h3 className="text-[13.5px] font-semibold text-[#F4F4F5]">
              Safe Opt-In Hands (UI Action Execution)
            </h3>
            <p className="text-[11.5px] text-[#A1A1AA]">
              Off by default. Enables “Run Step” & “Run For Me” on guided controls, while hard-blocking terminals, UAC, and password managers and confirming destructive/financial clicks.
            </p>
          </div>
          <label className="inline-flex items-center gap-2 cursor-pointer text-[12px] font-medium text-[#F4F4F5]">
            <input
              type="checkbox"
              data-testid="hands-enabled-toggle"
              checked={Boolean(settings.hands_enabled)}
              onChange={(e) =>
                void onUpdateSettings({ hands_enabled: e.target.checked })
              }
              className="rounded border-white/20 bg-[#09090B]"
            />
            <span>{settings.hands_enabled ? "Enabled" : "Disabled"}</span>
          </label>
        </div>
        {protectedApps.length > 0 && (
          <div className="flex flex-wrap gap-1 pt-1">
            {protectedApps.map((app) => (
              <span
                key={app}
                className="px-2 py-0.5 rounded bg-rose-500/10 border border-rose-400/20 text-[10px] font-mono text-rose-200"
              >
                {app}
              </span>
            ))}
          </div>
        )}
      </section>
    </div>
  );
};
