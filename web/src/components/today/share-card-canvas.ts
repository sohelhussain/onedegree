import type { ShareCardModel } from "./day-complete-model";

export const SHARE_CARD_WIDTH = 1080;
export const SHARE_CARD_HEIGHT = 1350;

async function resolveAppCanvasFonts(): Promise<{
  sansFamily: string;
  displayFamily: string;
}> {
  let sansFamily = "system-ui, -apple-system, BlinkMacSystemFont, sans-serif";
  let displayFamily = sansFamily;

  if (typeof window === "undefined" || typeof document === "undefined") {
    return { sansFamily, displayFamily };
  }

  try {
    const bodyFamily = window.getComputedStyle(document.body).fontFamily;
    if (bodyFamily && bodyFamily.trim().length > 0) {
      sansFamily = bodyFamily;
    }
    const probe = document.querySelector(".font-game");
    if (probe) {
      const gameFamily = window.getComputedStyle(probe).fontFamily;
      if (gameFamily && gameFamily.trim().length > 0) {
        displayFamily = gameFamily;
      }
    }

    if ("fonts" in document && document.fonts) {
      await Promise.race([
        Promise.all([
          document.fonts.load(`700 48px ${sansFamily}`),
          document.fonts.load(`500 28px ${sansFamily}`),
        ]),
        new Promise<void>((resolve) => {
          window.setTimeout(resolve, 600);
        }),
      ]);
    }
  } catch {
    // Fall back gracefully to system-ui
  }

  return { sansFamily, displayFamily };
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, r);
}

function drawLogoMarkCanvas(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  size: number
) {
  const scale = size / 48;
  ctx.save();
  ctx.translate(x, y);
  ctx.scale(scale, scale);

  drawRoundedRect(ctx, 2, 2, 44, 44, 14);
  ctx.fillStyle = "#121620";
  ctx.fill();
  ctx.lineWidth = 2;
  ctx.strokeStyle = "#273045";
  ctx.stroke();

  // Baseline horizon
  ctx.beginPath();
  ctx.setLineDash([3, 3]);
  ctx.moveTo(11, 32);
  ctx.lineTo(37, 32);
  ctx.strokeStyle = "#475569";
  ctx.lineWidth = 2;
  ctx.lineCap = "round";
  ctx.stroke();
  ctx.setLineDash([]);

  // 1-degree trajectory arc
  ctx.beginPath();
  ctx.moveTo(11, 32);
  ctx.bezierCurveTo(20, 31.5, 29, 26, 36.5, 14.5);
  ctx.strokeStyle = "#34D399";
  ctx.lineWidth = 3;
  ctx.stroke();

  // Gold beacon dot & degree ring
  ctx.beginPath();
  ctx.arc(36.5, 14.5, 3.2, 0, Math.PI * 2);
  ctx.fillStyle = "#F5B942";
  ctx.fill();

  ctx.beginPath();
  ctx.arc(21, 15, 2.5, 0, Math.PI * 2);
  ctx.strokeStyle = "#F4F6FB";
  ctx.lineWidth = 1.6;
  ctx.stroke();

  ctx.restore();
}

function drawRouteGraphicCanvas(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number
) {
  ctx.save();
  ctx.translate(x, y);

  drawRoundedRect(ctx, 0, 0, w, h, 36);
  ctx.fillStyle = "#0D1119";
  ctx.fill();
  ctx.lineWidth = 2;
  ctx.strokeStyle = "#1E293B";
  ctx.stroke();

  const sx = 86;
  const sy = h - 76;
  const cx = w * 0.5;
  const cy = 54;
  const ex = w - 86;
  const ey = 96;

  // Flat 0-deg baseline dashed
  ctx.beginPath();
  ctx.setLineDash([10, 10]);
  ctx.moveTo(sx, sy);
  ctx.lineTo(ex, sy);
  ctx.strokeStyle = "#334155";
  ctx.lineWidth = 4;
  ctx.lineCap = "round";
  ctx.stroke();
  ctx.setLineDash([]);

  // 1-deg tilted solid trajectory
  ctx.beginPath();
  ctx.moveTo(sx, sy);
  ctx.quadraticCurveTo(cx, cy, ex, ey);
  ctx.strokeStyle = "#34D399";
  ctx.lineWidth = 8;
  ctx.lineCap = "round";
  ctx.stroke();

  // Start dot
  ctx.beginPath();
  ctx.arc(sx, sy, 11, 0, Math.PI * 2);
  ctx.fillStyle = "#94A3B8";
  ctx.fill();

  // Goal beacon ring
  ctx.beginPath();
  ctx.arc(ex, ey, 22, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(245, 185, 66, 0.16)";
  ctx.fill();
  ctx.lineWidth = 5;
  ctx.strokeStyle = "#F5B942";
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(ex, ey, 8, 0, Math.PI * 2);
  ctx.fillStyle = "#F5B942";
  ctx.fill();

  // Plane positioned near goal
  const px = ex - 56;
  const py = ey + 2;
  ctx.save();
  ctx.translate(px, py);
  ctx.rotate(-0.12);
  ctx.beginPath();
  ctx.moveTo(-22, -14);
  ctx.lineTo(26, 0);
  ctx.lineTo(-22, 14);
  ctx.lineTo(-13, 0);
  ctx.closePath();
  ctx.fillStyle = "#F4F6FB";
  ctx.fill();
  ctx.restore();

  ctx.restore();
}

export async function renderShareCardBlob(model: ShareCardModel): Promise<Blob> {
  const { sansFamily, displayFamily } = await resolveAppCanvasFonts();

  const canvas = document.createElement("canvas");
  canvas.width = SHARE_CARD_WIDTH;
  canvas.height = SHARE_CARD_HEIGHT;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new Error("Could not initialize 2D canvas context");
  }

  // Background gradient (dark shadcn palette, subtle ambient emerald glow)
  const bgGrad = ctx.createLinearGradient(0, 0, 0, SHARE_CARD_HEIGHT);
  bgGrad.addColorStop(0, "#090B10");
  bgGrad.addColorStop(1, "#0E131D");
  ctx.fillStyle = bgGrad;
  ctx.fillRect(0, 0, SHARE_CARD_WIDTH, SHARE_CARD_HEIGHT);

  const glow = ctx.createRadialGradient(
    SHARE_CARD_WIDTH * 0.5,
    340,
    40,
    SHARE_CARD_WIDTH * 0.5,
    340,
    480
  );
  glow.addColorStop(0, "rgba(52, 211, 153, 0.12)");
  glow.addColorStop(1, "rgba(52, 211, 153, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, SHARE_CARD_WIDTH, SHARE_CARD_HEIGHT);

  // Outer card frame
  drawRoundedRect(ctx, 56, 56, SHARE_CARD_WIDTH - 112, SHARE_CARD_HEIGHT - 112, 48);
  ctx.fillStyle = "#121620";
  ctx.fill();
  ctx.lineWidth = 3;
  ctx.strokeStyle = "#273045";
  ctx.stroke();

  // Top brand header
  drawLogoMarkCanvas(ctx, 112, 112, 84);
  ctx.fillStyle = "#F4F6FB";
  ctx.font = `700 40px ${sansFamily}`;
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  ctx.fillText("1degree", 220, 144);

  ctx.fillStyle = "#34D399";
  ctx.font = `600 24px ${sansFamily}`;
  ctx.fillText(model.tagline.toUpperCase(), 220, 182);

  // Day N headline
  ctx.fillStyle = "#F4F6FB";
  ctx.font = `800 112px ${displayFamily}`;
  ctx.fillText(model.headline, 112, 340);

  ctx.fillStyle = "#94A3B8";
  ctx.font = `500 36px ${sansFamily}`;
  ctx.fillText(model.tagline, 112, 430);

  // Route graphic
  drawRouteGraphicCanvas(ctx, 112, 500, SHARE_CARD_WIDTH - 224, 240);

  // Optional streak & coins pills
  let currentY = 810;
  let pillX = 112;

  if (model.streak !== null) {
    const label = `${model.streak} ${model.streak === 1 ? "day" : "days"} streak`;
    ctx.font = `700 30px ${sansFamily}`;
    const width = Math.ceil(ctx.measureText(label).width) + 72;
    drawRoundedRect(ctx, pillX, currentY, width, 74, 37);
    ctx.fillStyle = "rgba(52, 211, 153, 0.14)";
    ctx.fill();
    ctx.lineWidth = 2;
    ctx.strokeStyle = "rgba(52, 211, 153, 0.45)";
    ctx.stroke();

    ctx.fillStyle = "#34D399";
    ctx.textBaseline = "middle";
    ctx.fillText(label, pillX + 36, currentY + 38);
    pillX += width + 24;
  }

  if (model.coins !== null) {
    const label = `+${model.coins} coins`;
    ctx.font = `700 30px ${sansFamily}`;
    const width = Math.ceil(ctx.measureText(label).width) + 72;
    drawRoundedRect(ctx, pillX, currentY, width, 74, 37);
    ctx.fillStyle = "rgba(245, 185, 66, 0.14)";
    ctx.fill();
    ctx.lineWidth = 2;
    ctx.strokeStyle = "rgba(245, 185, 66, 0.45)";
    ctx.stroke();

    ctx.fillStyle = "#F5B942";
    ctx.textBaseline = "middle";
    ctx.fillText(label, pillX + 36, currentY + 38);
  }

  if (model.streak !== null || model.coins !== null) {
    currentY += 116;
  }

  // Optional goal names rendered strictly via fillText
  if (model.goalNames.length > 0) {
    ctx.fillStyle = "#94A3B8";
    ctx.font = `600 24px ${sansFamily}`;
    ctx.textBaseline = "top";
    ctx.fillText("ACTIVE GOALS", 112, currentY);
    currentY += 44;

    let chipX = 112;
    const maxRight = SHARE_CARD_WIDTH - 112;
    ctx.font = `600 28px ${sansFamily}`;

    const items =
      model.extraGoalsCount > 0
        ? [...model.goalNames, `+${model.extraGoalsCount} more`]
        : model.goalNames;

    for (const goalName of items) {
      const chipWidth = Math.min(maxRight - 112, Math.ceil(ctx.measureText(goalName).width) + 52);
      if (chipX + chipWidth > maxRight) {
        chipX = 112;
        currentY += 72;
      }
      if (currentY > SHARE_CARD_HEIGHT - 220) break;

      drawRoundedRect(ctx, chipX, currentY, chipWidth, 58, 29);
      ctx.fillStyle = "#192030";
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = "#273045";
      ctx.stroke();

      ctx.fillStyle = "#E2E8F0";
      ctx.textBaseline = "middle";
      ctx.fillText(goalName, chipX + 26, currentY + 30, chipWidth - 52);
      chipX += chipWidth + 16;
    }
  }

  // Footer
  ctx.beginPath();
  ctx.moveTo(112, SHARE_CARD_HEIGHT - 170);
  ctx.lineTo(SHARE_CARD_WIDTH - 112, SHARE_CARD_HEIGHT - 170);
  ctx.strokeStyle = "#1E293B";
  ctx.lineWidth = 2;
  ctx.stroke();

  ctx.fillStyle = "#64748B";
  ctx.font = `600 30px ${sansFamily}`;
  ctx.textBaseline = "middle";
  ctx.fillText("Small daily shifts. Steady altitude.", 112, SHARE_CARD_HEIGHT - 115);

  ctx.fillStyle = "#34D399";
  ctx.textAlign = "right";
  ctx.font = `700 32px ${sansFamily}`;
  ctx.fillText(model.footer, SHARE_CARD_WIDTH - 112, SHARE_CARD_HEIGHT - 115);
  ctx.textAlign = "left";

  return new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (blob) {
        resolve(blob);
      } else {
        reject(new Error("Could not export share card PNG"));
      }
    }, "image/png");
  });
}

export function triggerPngDownload(blob: Blob, dayNumber: number): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = `1degree-day-${dayNumber}.png`;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 1500);
}
