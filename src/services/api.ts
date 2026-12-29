import { invoke } from "@tauri-apps/api/core";
import { FEATURED_WALLPAPERS, MOCK_WALLPAPERS, mockSearch } from "@/lib/mock-data";
import { useSettingsStore } from "@/stores/use-settings-store";
import type { SearchQuery, SearchResponse, Wallpaper } from "@/types";

export const isTauriRuntime =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function delay(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Every search request is supposed to travel through the Rust core.
 * In a plain browser (design preview / web build) we fall back to the
 * bundled Wallhaven catalogue so the interface stays fully explorable.
 */
export async function searchWallpapers(query: SearchQuery): Promise<SearchResponse> {
  const settings = useSettingsStore.getState().settings;
  const apiKey = (query.apiKey ?? settings.wallhavenApiKey).trim() || undefined;
  const enriched: SearchQuery = { ...query, apiKey };

  if (isTauriRuntime) {
    try {
      return await invoke<SearchResponse>("search_wallpapers", { query: enriched });
    } catch (error) {
      console.warn("[wallflow] search_wallpapers failed, using local catalogue", error);
    }
  }

  await delay(360 + (query.page % 3) * 140);
  return mockSearch(enriched);
}

export async function getFeaturedWallpapers(): Promise<Wallpaper[]> {
  if (isTauriRuntime) {
    try {
      return await invoke<Wallpaper[]>("get_featured_wallpapers");
    } catch (error) {
      console.warn("[wallflow] get_featured_wallpapers failed", error);
    }
  }
  await delay(240);
  return FEATURED_WALLPAPERS;
}

export async function getWallpaperDetails(
  _providerId: string,
  wallpaperId: string,
): Promise<Wallpaper | null> {
  if (isTauriRuntime) {
    const settings = useSettingsStore.getState().settings;
    try {
      return await invoke<Wallpaper>("get_wallpaper_details", {
        providerId: "wallhaven",
        wallpaperId,
        apiKey: settings.wallhavenApiKey.trim() || null,
      });
    } catch (error) {
      console.warn("[wallflow] get_wallpaper_details failed", error);
    }
  }
  await delay(180);
  return MOCK_WALLPAPERS.find((wallpaper) => wallpaper.id === wallpaperId) ?? null;
}
