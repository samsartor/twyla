// Ambient type declaration for the Typst-injected `virtual:weather` module.

declare module "virtual:weather" {
  export interface WeatherRow {
    month: string;
    season: "Winter" | "Spring" | "Summer" | "Autumn";
    temp_c: number;
    rain_mm: number;
    sun_hrs: number;
    wind_kph: number;
  }

  export interface WeatherPayload {
    station: string;
    location: string;
    year: number;
    rows: WeatherRow[];
  }

  const weather: WeatherPayload;
  export default weather;
}
