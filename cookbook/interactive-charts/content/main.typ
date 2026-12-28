#import template: kpi-card

#set document(
  title: "Kestrel Observatory Weather Log",
  description: "Build-time CSV parsing in Typst paired with a virtual-module interactive SVG chart.",
)

// Read and parse CSV at build time right inside Typst.
#let raw-rows = csv("/data/readings.csv", row-type: dictionary)
#let readings = raw-rows.map(r => (
  month: r.month,
  season: r.season,
  temp_c: float(r.temp_c),
  rain_mm: int(r.rain_mm),
  sun_hrs: int(r.sun_hrs),
  wind_kph: float(r.wind_kph),
))

// Compute static SSR KPIs at compile time.
#let warmest = readings.fold(readings.first(), (best, r) => if r.temp_c > best.temp_c { r } else { best })
#let wettest = readings.fold(readings.first(), (best, r) => if r.rain_mm > best.rain_mm { r } else { best })
#let annual-sun = readings.map(r => r.sun_hrs).sum()
#let mean-temp = calc.round(readings.map(r => r.temp_c).sum() / readings.len(), digits: 1)

#let payload = (
  station: "Kestrel Observatory",
  location: "Northmoor Ridge · 412 m",
  year: 2025,
  rows: readings,
)

#html.elem("header", attrs: (class: "dash-header"), {
  html.div({
    html.span(class: "eyebrow", payload.location + " · " + str(payload.year))
    [= Kestrel Observatory Weather Log]
  })
  html.span(class: "data-pill", "12 months · virtual:weather")
})

// Static SSR summary cards computed in Typst from `/data/readings.csv`.
#html.div(class: "kpi-grid", {
  kpi-card("Warmest Month", warmest.month + " · " + str(warmest.temp_c) + " °C", "Annual mean " + str(mean-temp) + " °C")
  kpi-card("Wettest Month", wettest.month + " · " + str(wettest.rain_mm) + " mm", "Peak coastal storm month")
  kpi-card("Annual Sunshine", str(annual-sun) + " hrs", "Measured via Campbell recorder")
})

// Mount target hydrated by `/script/chart.ts`.
#html.div(id: "weather-chart", class: "chart-shell")[]

// Pass the structured Typst dictionary directly into TypeScript as a virtual module.
#asset.js("/script/chart.ts", modules: ("virtual:weather": payload))
