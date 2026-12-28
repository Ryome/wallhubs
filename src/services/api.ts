import { invoke } from "@tauri-apps/api/core";
import {
  FEATURED_WALLPAPERS,
  mockSearch,
  mockWallpapersForProvider,
} from "@/lib/mock-data";
import { useSettingsStore } from "@/stores/use-settings-store";
import type { SearchQuery, SearchResponse, Wallpaper } from "@/types";

export const isTauriRuntime =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function delay(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * Every provider request is supposed to travel through the Rust core.
 * In a plain browser (design preview / web build) we fall back to the
 * bundled catalogue so the interface stays fully explorable.
 */
export async function searchWallpapers(query: SearchQuery): Promise<SearchResponse> {
  const settings = useSettingsStore.getState().settings;
  const apiKeys = {
    wallhaven: query.apiKeys?.wallhaven ?? query.apiKey ?? settings.wallhavenApiKey,
    openverse: query.apiKeys?.openverse ?? "",
    unsplash: query.apiKeys?.unsplash ?? settings.unsplashApiKey,
    pexels: query.apiKeys?.pexels ?? settings.pexelsApiKey,
    pixabay: query.apiKeys?.pixabay ?? settings.pixabayApiKey,
  };
  const enriched: SearchQuery = {
    ...query,
    apiKey: apiKeys.wallhaven.trim() || undefined,
    apiKeys: {
      wallhaven: apiKeys.wallhaven.trim(),
      unsplash: apiKeys.unsplash.trim(),
      pexels: apiKeys.pexels.trim(),
      pixabay: apiKeys.pixabay.trim(),
    },
  };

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
  providerId: string,
  wallpaperId: string,
): Promise<Wallpaper | null> {
  if (isTauriRuntime) {
    const settings = useSettingsStore.getState().settings;
    const apiKey =
      providerId === "wallhaven"
        ? settings.wallhavenApiKey
        : providerId === "unsplash"
          ? settings.unsplashApiKey
          : providerId === "pexels"
            ? settings.pexelsApiKey
            : providerId === "pixabay"
              ? settings.pixabayApiKey
              : "";
    try {
      return await invoke<Wallpaper>("get_wallpaper_details", {
        providerId,
        wallpaperId,
        apiKey: apiKey.trim() || null,
      });
    } catch (error) {
      console.warn("[wallflow] get_wallpaper_details failed", error);
    }
  }
  await delay(180);
  const catalogue =
    providerId === "wallhaven" ||
    providerId === "openverse" ||
    providerId === "unsplash" ||
    providerId === "pexels" ||
    providerId === "pixabay"
      ? mockWallpapersForProvider(providerId)
      : [];
  return (
    catalogue.find((wallpaper) => wallpaper.id === wallpaperId) ?? null
  );
}
