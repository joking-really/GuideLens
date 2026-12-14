import React, { useEffect, useRef, useState } from "react";
import { ask, hideQuickAsk, onQuickAskSummoned } from "../lib/ipc";

export const CursorAskBar: React.FC = () => {
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [reply, setReply] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    inputRef.current?.focus();
    const unlistenPromise = onQuickAskSummoned(() => {
      setReply(null);
      setError(null);
      setTimeout(() => inputRef.current?.focus(), 20);
    });
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void hideQuickAsk();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = query.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    setError(null);
    setReply(null);
    try {
      const res = await ask(trimmed);
      const first = res.resolved_steps[0]?.instruction_line ?? "Done.";
      setReply(first);
      setQuery("");
      setTimeout(() => {
        void hideQuickAsk();
      }, 900);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not run Quick Ask.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      data-testid="cursor-ask-bar"
      className="w-screen h-screen flex flex-col justify-center px-2.5 py-2 bg-[#0D0E12]/90 text-[#F4F4F5] rounded-2xl border border-white/[0.14] shadow-[0_18px_40px_rgba(0,0,0,0.45)] backdrop-blur-2xl select-none"
    >
      <form onSubmit={handleSubmit} className="flex items-center gap-2">
        <span className="w-7 h-7 rounded-lg bg-sky-500/15 border border-sky-400/25 flex items-center justify-center shrink-0 text-sky-300">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" className="w-3.5 h-3.5" aria-hidden="true">
            <path d="M8 2v2M8 12v2M2 8h2M12 8h2M4 4l1.5 1.5M10.5 10.5L12 12M12 4l-1.5 1.5M5.5 10.5L4 12" strokeLinecap="round" />
          </svg>
        </span>
        <input
          ref={inputRef}
          data-testid="cursor-ask-input"
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Ask about what's under your cursor, or say 'remind me…'"
          className="flex-1 bg-transparent text-[12.5px] text-[#F4F4F5] placeholder:text-[#71717A] focus:outline-none"
          disabled={busy}
        />
        <button
          type="submit"
          disabled={busy || !query.trim()}
          aria-label="Send Quick Ask"
          className="w-7 h-7 rounded-lg bg-[#E4E4E7] text-[#09090B] flex items-center justify-center disabled:opacity-40 hover:bg-white transition-colors"
        >
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" className="w-3.5 h-3.5" aria-hidden="true">
            <path d="M8 12V4M4.5 7.5L8 4l3.5 3.5" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
        <button
          type="button"
          onClick={() => void hideQuickAsk()}
          aria-label="Dismiss Quick Ask"
          className="w-6 h-6 rounded-md text-[#71717A] hover:text-[#F4F4F5] flex items-center justify-center"
        >
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" className="w-3.5 h-3.5" aria-hidden="true">
            <path d="M4 4l8 8M12 4l-8 8" strokeLinecap="round" />
          </svg>
        </button>
      </form>
      {(reply || error) && (
        <div
          className={`mt-1 px-1 text-[11px] truncate ${
            error ? "text-rose-400" : "text-emerald-300"
          }`}
        >
          {error ?? reply}
        </div>
      )}
    </div>
  );
};
