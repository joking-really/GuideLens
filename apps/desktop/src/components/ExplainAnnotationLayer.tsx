import React, { useState } from "react";
import type { AnnotationMark, AnnotationScene, ExplainCard } from "../types";

export interface ExplainAnnotationLayerProps {
  scene: AnnotationScene;
  viewport: { w: number; h: number };
  onClose?: () => void;
}

const TONE_HEX: Record<string, string> = {
  accent: "#38BDF8",
  sky: "#38BDF8",
  info: "#38BDF8",
  emerald: "#34D399",
  good: "#34D399",
  amber: "#FBBF24",
  warn: "#FBBF24",
  coral: "#FB7185",
  danger: "#FB7185",
  violet: "#A78BFA",
};

function toneColor(tone?: string | null): string {
  if (!tone) return "#38BDF8";
  return TONE_HEX[tone.toLowerCase()] ?? "#38BDF8";
}

function frac(v: number): number {
  if (!Number.isFinite(v)) return 0;
  return v > 1 && v <= 1000 ? v / 1000 : Math.max(0, Math.min(1, v));
}

const QuizCardBody: React.FC<{ card: ExplainCard }> = ({ card }) => {
  const [selected, setSelected] = useState<Record<number, string>>({});
  const questions = card.questions ?? [];

  return (
    <div className="space-y-2.5">
      {questions.map((q, qi) => {
        const chosen = selected[qi];
        const isCorrect = chosen !== undefined && chosen === q.answer;
        return (
          <div key={qi} className="space-y-1.5">
            <div className="text-[11.5px] font-medium text-[#F4F4F5]">{q.text}</div>
            <div className="grid grid-cols-1 gap-1">
              {q.options.map((opt) => {
                const picked = chosen === opt;
                const toneClass = picked
                  ? opt === q.answer
                    ? "bg-emerald-500/20 border-emerald-400/50 text-emerald-200"
                    : "bg-rose-500/20 border-rose-400/50 text-rose-200"
                  : "bg-white/[0.04] border-white/[0.1] text-[#D4D4D8] hover:bg-white/[0.08]";
                return (
                  <button
                    key={opt}
                    type="button"
                    onClick={() => setSelected((prev) => ({ ...prev, [qi]: opt }))}
                    className={`text-left px-2 py-1 rounded-md border text-[11px] transition-colors ${toneClass}`}
                  >
                    {opt}
                  </button>
                );
              })}
            </div>
            {chosen !== undefined && (
              <div
                className={`text-[10.5px] ${
                  isCorrect ? "text-emerald-300" : "text-amber-300"
                }`}
              >
                {isCorrect ? "Correct!" : `Answer: ${q.answer}`}
                {q.explain ? ` — ${q.explain}` : ""}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
};

const ExplainCardItem: React.FC<{ card: ExplainCard }> = ({ card }) => {
  const accent = toneColor(card.tone);
  const kind = card.kind.toLowerCase();

  return (
    <div
      data-testid={`explain-card-${card.id}`}
      style={{ borderColor: `${accent}55` }}
      className="w-[320px] max-w-[calc(100vw-32px)] rounded-xl bg-[#0D0E12]/[0.86] border backdrop-blur-xl p-3 text-[#F4F4F5] shadow-[0_14px_34px_rgba(0,0,0,0.45)] pointer-events-auto"
    >
      <div className="flex items-center justify-between gap-2 mb-2">
        <span
          style={{ color: accent }}
          className="text-[10px] font-semibold uppercase tracking-wider"
        >
          {kind}
        </span>
        <span className="text-[12px] font-semibold text-[#F4F4F5] truncate">
          {card.title}
        </span>
      </div>

      {card.body && (
        <p className="text-[11.5px] text-[#D4D4D8] leading-relaxed mb-1.5">
          {card.body}
        </p>
      )}

      {kind === "flow" && (card.nodes?.length ?? 0) > 0 && (
        <div className="flex flex-wrap items-center gap-1.5">
          {card.nodes!.map((n, idx) => (
            <React.Fragment key={n.id}>
              <span
                style={{ borderColor: `${toneColor(n.tone ?? card.tone)}66` }}
                className="px-2 py-1 rounded-lg bg-white/[0.05] border text-[11px] font-medium"
              >
                {n.text}
              </span>
              {idx < card.nodes!.length - 1 && (
                <span className="text-[#71717A] text-[11px]">→</span>
              )}
            </React.Fragment>
          ))}
        </div>
      )}

      {kind === "timeline" && (card.events?.length ?? 0) > 0 && (
        <div className="space-y-1.5 border-l border-white/[0.14] pl-2.5">
          {card.events!.map((ev, i) => (
            <div key={i} className="text-[11px]">
              <span style={{ color: accent }} className="font-semibold mr-1.5">
                {ev.when}:
              </span>
              <span className="text-[#D4D4D8]">{ev.text}</span>
            </div>
          ))}
        </div>
      )}

      {kind === "bars" && (card.bars?.length ?? 0) > 0 && (
        <div className="space-y-1.5">
          {(() => {
            const maxVal = Math.max(...card.bars!.map((b) => Math.abs(b.value)), 1);
            return card.bars!.map((b, i) => (
              <div key={i} className="space-y-0.5">
                <div className="flex justify-between text-[10.5px] text-[#D4D4D8]">
                  <span>{b.label}</span>
                  <span className="tabular-nums">{b.value}</span>
                </div>
                <div className="h-1.5 rounded-full bg-white/[0.08] overflow-hidden">
                  <div
                    style={{
                      width: `${Math.max(4, Math.min(100, (Math.abs(b.value) / maxVal) * 100))}%`,
                      backgroundColor: toneColor(b.tone ?? card.tone),
                    }}
                    className="h-full rounded-full"
                  />
                </div>
              </div>
            ));
          })()}
        </div>
      )}

      {kind === "math" && (card.math_steps?.length ?? 0) > 0 && (
        <div className="space-y-1 font-mono text-[11px]">
          {card.math_steps!.map((ms, i) => (
            <div key={i} className="px-2 py-1 rounded bg-white/[0.04]">
              <div className="text-[#F4F4F5]">{ms.expr}</div>
              {ms.note && <div className="text-[10px] text-[#A1A1AA]">{ms.note}</div>}
            </div>
          ))}
        </div>
      )}

      {kind === "quiz" && (card.questions?.length ?? 0) > 0 && (
        <QuizCardBody card={card} />
      )}

      {kind === "table" && (card.columns?.length ?? 0) > 0 && (
        <div className="overflow-x-auto">
          <table className="w-full text-[10.5px] text-left border-collapse">
            <thead>
              <tr className="border-b border-white/[0.12] text-[#A1A1AA]">
                {card.columns!.map((c, idx) => (
                  <th key={idx} className="py-1 pr-2 font-medium">
                    {c}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {(card.rows ?? []).map((row, rIdx) => (
                <tr key={rIdx} className="border-b border-white/[0.06]">
                  {row.map((cell, cIdx) => (
                    <td key={cIdx} className="py-1 pr-2 text-[#E4E4E7]">
                      {cell}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {(card.items?.length ?? 0) > 0 && (
        <ul className="list-disc pl-4 space-y-0.5 text-[11px] text-[#D4D4D8]">
          {card.items!.map((item, idx) => (
            <li key={idx}>{item}</li>
          ))}
        </ul>
      )}
    </div>
  );
};

function renderSvgMark(mark: AnnotationMark, w: number, h: number) {
  const color = toneColor(mark.tone);
  const kind = mark.kind.toLowerCase();

  if ((kind === "arrow" || kind === "connect") && mark.from && mark.to) {
    const x1 = frac(mark.from[0]) * w;
    const y1 = frac(mark.from[1]) * h;
    const x2 = frac(mark.to[0]) * w;
    const y2 = frac(mark.to[1]) * h;
    return (
      <g key={mark.id}>
        <line
          x1={x1}
          y1={y1}
          x2={x2}
          y2={y2}
          stroke={color}
          strokeWidth={2.5}
          strokeLinecap="round"
        />
        <circle cx={x2} cy={y2} r={4.5} fill={color} />
        {mark.label && (
          <text
            x={(x1 + x2) / 2}
            y={(y1 + y2) / 2 - 8}
            fill="#F4F4F5"
            fontSize="12"
            fontWeight="600"
            textAnchor="middle"
          >
            {mark.label}
          </text>
        )}
      </g>
    );
  }

  const rect = mark.rect ?? [0.1, 0.1, 0.15, 0.08];
  const rx = frac(rect[0]) * w;
  const ry = frac(rect[1]) * h;
  const rw = Math.max(16, frac(rect[2]) * w);
  const rh = Math.max(16, frac(rect[3]) * h);

  return (
    <g key={mark.id}>
      {kind === "underline" ? (
        <line
          x1={rx}
          y1={ry + rh}
          x2={rx + rw}
          y2={ry + rh}
          stroke={color}
          strokeWidth={3}
          strokeLinecap="round"
        />
      ) : kind === "circle" || kind === "ring" || kind === "spotlight" ? (
        <ellipse
          cx={rx + rw / 2}
          cy={ry + rh / 2}
          rx={rw / 2}
          ry={rh / 2}
          fill={`${color}18`}
          stroke={color}
          strokeWidth={2.2}
        />
      ) : (
        <rect
          x={rx}
          y={ry}
          width={rw}
          height={rh}
          rx={8}
          fill={`${color}1F`}
          stroke={color}
          strokeWidth={2}
        />
      )}

      {(mark.label || mark.number != null) && (
        <g transform={`translate(${rx}, ${Math.max(20, ry - 8)})`}>
          <rect
            x={0}
            y={-15}
            width={Math.min(240, ((mark.label?.length ?? 2) * 7 + 26))}
            height={20}
            rx={6}
            fill="#0D0E12"
            fillOpacity={0.86}
            stroke={color}
            strokeWidth={1}
          />
          <text x={8} y={-1} fill="#F4F4F5" fontSize="11" fontWeight="600">
            {mark.number != null ? `${mark.number}. ` : ""}
            {mark.label ?? ""}
          </text>
        </g>
      )}
    </g>
  );
}

export const ExplainAnnotationLayer: React.FC<ExplainAnnotationLayerProps> = ({
  scene,
  viewport,
  onClose,
}) => {
  const marks = scene.marks ?? [];
  const cards = scene.cards ?? [];

  if (marks.length === 0 && cards.length === 0) {
    return null;
  }

  return (
    <div
      data-testid="explain-annotation-layer"
      className={`absolute inset-0 pointer-events-none overflow-hidden ${
        scene.dim_background ? "bg-black/30" : ""
      }`}
    >
      <svg
        width={viewport.w}
        height={viewport.h}
        className="absolute inset-0 w-full h-full pointer-events-none"
      >
        {marks.map((m) => renderSvgMark(m, viewport.w, viewport.h))}
      </svg>

      {(scene.title || cards.length > 0) && (
        <div className="absolute top-16 right-6 flex flex-col items-end gap-2.5 max-h-[calc(100vh-120px)] overflow-y-auto pointer-events-none">
          {scene.title && (
            <div className="flex items-center gap-2 px-3 py-1.5 rounded-full bg-[#0D0E12]/90 border border-white/[0.14] text-[12px] font-semibold text-[#F4F4F5] shadow-lg pointer-events-auto">
              <span>{scene.title}</span>
              {onClose && (
                <button
                  type="button"
                  onClick={onClose}
                  aria-label="Dismiss annotations"
                  className="text-[11px] text-[#A1A1AA] hover:text-white ml-1"
                >
                  ✕
                </button>
              )}
            </div>
          )}
          {cards.map((card) => (
            <ExplainCardItem key={card.id} card={card} />
          ))}
        </div>
      )}
    </div>
  );
};
