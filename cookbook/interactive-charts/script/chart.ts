// Interactive SVG bar + trend-line chart powered by Twyla's `virtual:weather` module.

import weather, { type WeatherRow } from "virtual:weather";

type MetricKey = "temp_c" | "rain_mm" | "sun_hrs" | "wind_kph";
type SeasonFilter = "All" | WeatherRow["season"];

interface MetricConfig {
  key: MetricKey;
  label: string;
  unit: string;
  color: string;
  decimals: number;
}

const METRICS: MetricConfig[] = [
  { key: "temp_c", label: "Temperature (°C)", unit: "°C", color: "#d97706", decimals: 1 },
  { key: "rain_mm", label: "Rainfall (mm)", unit: "mm", color: "#0284c7", decimals: 0 },
  { key: "sun_hrs", label: "Sunshine (hrs)", unit: "hrs", color: "#ca8a04", decimals: 0 },
  { key: "wind_kph", label: "Wind (km/h)", unit: "km/h", color: "#0f766e", decimals: 1 },
];

const SEASONS: SeasonFilter[] = ["All", "Winter", "Spring", "Summer", "Autumn"];
const SVG_NS = "http://www.w3.org/2000/svg";

function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | number>,
  text?: string,
): SVGElementTagNameMap[K] {
  const node = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    node.setAttribute(k, String(v));
  }
  if (text !== undefined) node.textContent = text;
  return node;
}

const root = document.getElementById("weather-chart");
if (root && weather.rows.length > 0) {
  let activeMetric: MetricConfig = METRICS[0]!;
  let activeSeason: SeasonFilter = "All";

  // Build static chrome once; re-render only the SVG plot + live summary.
  root.innerHTML = "";

  const toolbar = document.createElement("div");
  toolbar.className = "chart-toolbar";

  const metricGroup = document.createElement("div");
  metricGroup.className = "control-group";
  metricGroup.setAttribute("role", "group");
  metricGroup.setAttribute("aria-label", "Weather metric");

  const metricButtons = new Map<MetricKey, HTMLButtonElement>();
  for (const metric of METRICS) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "metric-btn";
    btn.textContent = metric.label;
    btn.addEventListener("click", () => {
      activeMetric = metric;
      render();
    });
    metricButtons.set(metric.key, btn);
    metricGroup.append(btn);
  }

  const seasonGroup = document.createElement("div");
  seasonGroup.className = "control-group season-group";
  seasonGroup.setAttribute("role", "group");
  seasonGroup.setAttribute("aria-label", "Filter by season");

  const seasonButtons = new Map<SeasonFilter, HTMLButtonElement>();
  for (const season of SEASONS) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "season-pill";
    btn.textContent = season;
    btn.addEventListener("click", () => {
      activeSeason = season;
      render();
    });
    seasonButtons.set(season, btn);
    seasonGroup.append(btn);
  }

  toolbar.append(metricGroup, seasonGroup);

  const metaRow = document.createElement("div");
  metaRow.className = "chart-meta";

  const stage = document.createElement("div");
  stage.className = "chart-stage";

  const tooltip = document.createElement("div");
  tooltip.className = "chart-tooltip";
  tooltip.hidden = true;
  tooltip.setAttribute("role", "status");

  stage.append(tooltip);
  root.append(toolbar, metaRow, stage);

  const fmt = (value: number, decimals: number): string => value.toFixed(decimals);

  const hideTooltip = (): void => {
    tooltip.hidden = true;
  };

  const showTooltip = (
    row: WeatherRow,
    value: number,
    mean: number,
    anchorX: number,
    anchorY: number,
  ): void => {
    const delta = value - mean;
    const sign = delta >= 0 ? "+" : "";
    tooltip.innerHTML = "";

    const head = document.createElement("div");
    head.className = "tooltip-head";
    head.textContent = `${row.month} ${weather.year} · ${row.season}`;

    const val = document.createElement("div");
    val.className = "tooltip-value";
    val.textContent = `${fmt(value, activeMetric.decimals)} ${activeMetric.unit}`;

    const diff = document.createElement("div");
    diff.className = "tooltip-delta";
    diff.textContent = `${sign}${fmt(delta, activeMetric.decimals)} ${activeMetric.unit} vs active mean`;

    tooltip.append(head, val, diff);
    tooltip.hidden = false;

    const stageRect = stage.getBoundingClientRect();
    const xPct = clamp((anchorX / 720) * 100, 14, 86);
    const yPx = Math.max(8, (anchorY / 270) * stageRect.height - 10);
    tooltip.style.left = `${xPct}%`;
    tooltip.style.top = `${yPx}px`;
  };

  const clamp = (n: number, min: number, max: number): number =>
    Math.max(min, Math.min(max, n));

  const render = (): void => {
    hideTooltip();

    for (const [key, btn] of metricButtons) {
      const selected = key === activeMetric.key;
      btn.classList.toggle("is-active", selected);
      btn.setAttribute("aria-pressed", selected ? "true" : "false");
    }
    for (const [season, btn] of seasonButtons) {
      const selected = season === activeSeason;
      btn.classList.toggle("is-active", selected);
      btn.setAttribute("aria-pressed", selected ? "true" : "false");
    }

    const rows = weather.rows;
    const matching =
      activeSeason === "All" ? rows : rows.filter((r) => r.season === activeSeason);
    const values = rows.map((r) => r[activeMetric.key]);
    const activeValues = matching.map((r) => r[activeMetric.key]);
    const mean = activeValues.reduce((sum, v) => sum + v, 0) / activeValues.length;
    const maxRaw = Math.max(...values);
    const yMax = Math.ceil((maxRaw * 1.15) / 5) * 5 || 10;

    metaRow.innerHTML = "";
    const scopeText = document.createElement("span");
    scopeText.textContent =
      activeSeason === "All"
        ? `Showing all 12 months · ${activeMetric.label}`
        : `Filtered: ${activeSeason} (${matching.length} months) · ${activeMetric.label}`;
    const meanText = document.createElement("strong");
    meanText.textContent = `Mean ${fmt(mean, activeMetric.decimals)} ${activeMetric.unit}`;
    metaRow.append(scopeText, meanText);

    // SVG layout coordinates
    const width = 720;
    const height = 270;
    const pad = { top: 22, right: 20, bottom: 34, left: 48 };
    const plotW = width - pad.left - pad.right;
    const plotH = height - pad.top - pad.bottom;

    const yFor = (val: number): number => pad.top + plotH - (val / yMax) * plotH;
    const step = plotW / rows.length;
    const barW = Math.min(34, step * 0.56);

    const svg = svgEl("svg", {
      viewBox: `0 0 ${width} ${height}`,
      class: "chart-svg",
      role: "img",
      "aria-label": `${weather.station} ${activeMetric.label} by month`,
    });

    // Horizontal gridlines + Y ticks
    const ticks = 4;
    for (let i = 0; i <= ticks; i++) {
      const val = (yMax / ticks) * i;
      const y = yFor(val);
      svg.append(
        svgEl("line", {
          x1: pad.left,
          y1: y,
          x2: width - pad.right,
          y2: y,
          class: i === 0 ? "axis-line" : "grid-line",
        }),
      );
      svg.append(
        svgEl(
          "text",
          {
            x: pad.left - 8,
            y: y + 4,
            "text-anchor": "end",
            class: "axis-label",
          },
          fmt(val, activeMetric.decimals === 1 && yMax < 35 ? 1 : 0),
        ),
      );
    }

    // Bars + X labels
    const linePoints: string[] = [];
    rows.forEach((row, idx) => {
      const val = row[activeMetric.key];
      const cx = pad.left + step * idx + step / 2;
      const y = yFor(val);
      const barH = Math.max(2, pad.top + plotH - y);
      const isMatch = activeSeason === "All" || row.season === activeSeason;

      linePoints.push(`${cx.toFixed(1)},${y.toFixed(1)}`);

      const group = svgEl("g", {
        class: isMatch ? "bar-group is-match" : "bar-group is-muted",
        tabindex: isMatch ? 0 : -1,
        role: "button",
        "aria-label": `${row.month} (${row.season}): ${fmt(val, activeMetric.decimals)} ${activeMetric.unit}`,
      });

      const bar = svgEl("rect", {
        x: cx - barW / 2,
        y,
        width: barW,
        height: barH,
        rx: 5,
        fill: activeMetric.color,
        class: "bar-rect",
      });

      const label = svgEl(
        "text",
        {
          x: cx,
          y: height - 11,
          "text-anchor": "middle",
          class: "axis-label",
        },
        row.month,
      );

      if (isMatch) {
        const trigger = (): void => showTooltip(row, val, mean, cx, y);
        group.addEventListener("pointerenter", trigger);
        group.addEventListener("focus", trigger);
        group.addEventListener("pointerleave", hideTooltip);
        group.addEventListener("blur", hideTooltip);
      }

      group.append(bar, label);
      svg.append(group);
    });

    // Subtle trend polyline across the year
    svg.append(
      svgEl("polyline", {
        points: linePoints.join(" "),
        fill: "none",
        stroke: activeMetric.color,
        class: "trend-line",
      }),
    );

    // Trend markers on matching points
    rows.forEach((row, idx) => {
      const isMatch = activeSeason === "All" || row.season === activeSeason;
      if (!isMatch) return;
      const cx = pad.left + step * idx + step / 2;
      const cy = yFor(row[activeMetric.key]);
      svg.append(
        svgEl("circle", {
          cx,
          cy,
          r: 3.4,
          fill: activeMetric.color,
          class: "trend-dot",
        }),
      );
    });

    // Live mean reference line + badge
    const meanY = yFor(mean);
    svg.append(
      svgEl("line", {
        x1: pad.left,
        y1: meanY,
        x2: width - pad.right,
        y2: meanY,
        class: "mean-line",
      }),
    );
    const meanTag = `Mean ${fmt(mean, activeMetric.decimals)} ${activeMetric.unit}`;
    const tagW = meanTag.length * 6.4 + 14;
    svg.append(
      svgEl("rect", {
        x: width - pad.right - tagW,
        y: Math.max(4, meanY - 20),
        width: tagW,
        height: 17,
        rx: 4,
        class: "mean-badge-bg",
      }),
    );
    svg.append(
      svgEl(
        "text",
        {
          x: width - pad.right - tagW / 2,
          y: Math.max(15.5, meanY - 8.5),
          "text-anchor": "middle",
          class: "mean-badge-text",
        },
        meanTag,
      ),
    );

    const existing = stage.querySelector("svg");
    if (existing) existing.remove();
    stage.prepend(svg);
  };

  render();
}
