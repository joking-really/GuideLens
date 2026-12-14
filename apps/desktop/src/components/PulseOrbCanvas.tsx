import React, { useEffect, useRef } from "react";
import type { CompanionEmotion } from "../companions/CompanionSprite";

export interface PulseOrbCanvasProps {
  emotion: CompanionEmotion;
  facing?: "left" | "right";
  size?: number;
  audioLevel?: number;
  className?: string;
}

const EMOTION_COLORS: Record<string, [string, string]> = {
  happy: ["#38BDF8", "#818CF8"],
  pointing: ["#38BDF8", "#22D3EE"],
  curious: ["#F59E0B", "#38BDF8"],
  thinking: ["#A78BFA", "#38BDF8"],
  celebrate: ["#34D399", "#38BDF8"],
  bonk: ["#F87171", "#FBBF24"],
  typing: ["#60A5FA", "#34D399"],
};

export const PulseOrbCanvas: React.FC<PulseOrbCanvasProps> = ({
  emotion,
  facing = "right",
  size = 64,
  audioLevel = 0,
  className = "",
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const levelRef = useRef(audioLevel);
  levelRef.current = audioLevel;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let ctx: CanvasRenderingContext2D | null = null;
    try {
      ctx = canvas.getContext("2d");
    } catch {
      ctx = null;
    }
    if (!ctx || typeof ctx.createRadialGradient !== "function") return;

    const palette = EMOTION_COLORS[emotion] ?? ["#38BDF8", "#818CF8"];
    let raf = 0;
    let start = performance.now();

    const draw = (now: number) => {
      if (!ctx || typeof ctx.createRadialGradient !== "function") return;
      const t = (now - start) / 1000;
      const lv = Math.max(0, Math.min(1, levelRef.current));
      const w = canvas.width;
      const h = canvas.height;
      const cx = w / 2;
      const cy = h / 2;
      const baseR = Math.min(w, h) * 0.28 * (1 + lv * 0.22);

      ctx.clearRect(0, 0, w, h);

      const halo = ctx.createRadialGradient(cx, cy, baseR * 0.2, cx, cy, baseR * 1.65);
      halo.addColorStop(0, `${palette[0]}99`);
      halo.addColorStop(0.55, `${palette[1]}44`);
      halo.addColorStop(1, "rgba(0,0,0,0)");
      ctx.fillStyle = halo;
      ctx.beginPath();
      ctx.arc(cx, cy, baseR * 1.65, 0, Math.PI * 2);
      ctx.fill();

      // Rotating gyro rings
      for (let i = 0; i < 2; i++) {
        ctx.save();
        ctx.translate(cx, cy);
        ctx.rotate(t * (i === 0 ? 1.4 : -1.1) + i * 0.9);
        ctx.scale(1, 0.56 + lv * 0.14);
        ctx.strokeStyle = i === 0 ? palette[0] : palette[1];
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.arc(0, 0, baseR * (1.18 + i * 0.18), 0, Math.PI * 2);
        ctx.stroke();
        ctx.restore();
      }

      // Luminous core
      const core = ctx.createRadialGradient(
        cx - baseR * 0.22,
        cy - baseR * 0.22,
        baseR * 0.1,
        cx,
        cy,
        baseR,
      );
      core.addColorStop(0, "#FFFFFF");
      core.addColorStop(0.45, palette[0]);
      core.addColorStop(1, palette[1]);
      ctx.fillStyle = core;
      ctx.beginPath();
      ctx.arc(cx, cy, baseR, 0, Math.PI * 2);
      ctx.fill();

      if (typeof requestAnimationFrame === "function") {
        raf = requestAnimationFrame(draw);
      }
    };

    draw(start);
    return () => {
      if (raf && typeof cancelAnimationFrame === "function") {
        cancelAnimationFrame(raf);
      }
    };
  }, [emotion, size]);

  return (
    <div
      data-testid="companion-sprite"
      data-companion="pulse_orb"
      data-emotion={emotion}
      data-facing={facing}
      style={{ width: size, height: size }}
      className={`relative flex items-center justify-center select-none pointer-events-none ${className}`}
    >
      <canvas
        ref={canvasRef}
        width={size}
        height={size}
        aria-label="Pulse Gyro Orb Companion"
        className="w-full h-full pointer-events-none"
      />
    </div>
  );
};
