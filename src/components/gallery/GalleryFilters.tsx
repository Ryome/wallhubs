import { useEffect } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Check, KeyRound, RotateCcw, ShieldCheck, X } from "lucide-react";
import { Link } from "react-router-dom";
import { CATEGORIES, PROVIDERS } from "@/lib/mock-data";
import { cn } from "@/lib/utils";
import type { SortKey } from "@/types";
import { useAppStore } from "@/stores/use-app-store";
import { useSettingsStore } from "@/stores/use-settings-store";
import { useWallpaperSearch } from "@/hooks/use-wallpapers";
import { Button } from "@/components/ui/button";

const SORTS: Array<{ id: SortKey; label: string }> = [
  { id: "relevance", label: "Relevance" },
  { id: "latest", label: "Latest" },
  { id: "popular", label: "Popular" },
  { id: "random", label: "Surprise me" },
];

const ASPECTS = ["16:9", "21:9", "16:10", "4:3", "9:16", "1:1"];

const RESOLUTIONS: Array<{ value: number | null; label: string }> = [
  { value: null, label: "Any" },
  { value: 1920, label: "1080p+" },
  { value: 2560, label: "1440p+" },
  { value: 3840, label: "4K" },
];

const PURITY_HINT =
  "SFW, Sketchy and NSFW are set once in Settings and apply to every search.";

function Chip({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={cn(
        "h-8 rounded-lg border px-3 text-[12.5px] font-medium transition-all duration-200",
        active
          ? "border-white/20 bg-white/[0.1] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.1)]"
          : "border-white/[0.06] bg-white/[0.02] text-mist-400 hover:border-white/12 hover:text-mist-200",
      )}
    >
      {children}
    </button>
  );
}

function SectionLabel({ children }: { children: React.ReactNode }) {
  return (
    <p className="mb-2.5 text-[10px] font-semibold uppercase tracking-[0.18em] text-mist-600">
      {children}
    </p>
  );
}

export function GalleryFilters({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const sort = useAppStore((state) => state.sort);
  const setSort = useAppStore((state) => state.setSort);
  const aspect = useAppStore((state) => state.aspect);
  const setAspect = useAppStore((state) => state.setAspect);
  const minWidth = useAppStore((state) => state.minWidth);
  const setMinWidth = useAppStore((state) => state.setMinWidth);
  const category = useAppStore((state) => state.category);
  const setCategory = useAppStore((state) => state.setCategory);
  const providers = useAppStore((state) => state.providers);
  const toggleProvider = useAppStore((state) => state.toggleProvider);
  const resetFilters = useAppStore((state) => state.resetFilters);
  const settings = useSettingsStore((state) => state.settings);

  const { data, isFetching } = useWallpaperSearch();
  const resultCount = data?.pages[0]?.total ?? 0;

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const defaultProviders = providers.length === 2 &&
    providers.includes("wallhaven") &&
    providers.includes("openverse");
  const activeCount =
    (aspect ? 1 : 0) +
    (minWidth ? 1 : 0) +
    (category ? 1 : 0) +
    (sort !== "relevance" ? 1 : 0) +
    (defaultProviders ? 0 : 1);

  return (
    <AnimatePresence>
      {open && (
        <>
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={onClose}
            className="fixed inset-0 z-[60] bg-black/55 backdrop-blur-sm"
          />
          <motion.aside
            initial={{ x: "100%" }}
            animate={{ x: 0 }}
            exit={{ x: "100%" }}
            transition={{ type: "spring", stiffness: 320, damping: 34 }}
            className="glass-strong fixed inset-y-0 right-0 z-[61] flex w-full max-w-[400px] flex-col border-l border-white/10"
          >
            <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-4">
              <div>
                <h2 className="font-display text-[15px] font-semibold tracking-[-0.01em]">
                  Refine results
                </h2>
                <p className="mt-0.5 text-[11.5px] text-mist-500">
                  {activeCount === 0
                    ? "Showing everything"
                    : `${activeCount} filter${activeCount > 1 ? "s" : ""} active`}
                </p>
              </div>
              <button
                onClick={onClose}
                className="grid h-9 w-9 place-items-center rounded-xl border border-white/[0.08] bg-white/[0.03] text-mist-400 transition-colors hover:bg-white/[0.07] hover:text-mist-100"
                aria-label="Close filters"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="flex-1 space-y-7 overflow-y-auto px-5 py-5">
              <section>
                <SectionLabel>Sort by</SectionLabel>
                <div className="grid grid-cols-2 gap-1.5">
                  {SORTS.map((option) => (
                    <Chip
                      key={option.id}
                      active={sort === option.id}
                      onClick={() => setSort(option.id)}
                    >
                      {option.label}
                    </Chip>
                  ))}
                </div>
              </section>

              <section>
                <SectionLabel>Aspect ratio</SectionLabel>
                <div className="flex flex-wrap gap-1.5">
                  <Chip active={aspect === null} onClick={() => setAspect(null)}>
                    Any
                  </Chip>
                  {ASPECTS.map((value) => (
                    <Chip
                      key={value}
                      active={aspect === value}
                      onClick={() => setAspect(aspect === value ? null : value)}
                    >
                      {value}
                    </Chip>
                  ))}
                </div>
              </section>

              <section>
                <SectionLabel>Minimum resolution</SectionLabel>
                <div className="flex flex-wrap gap-1.5">
                  {RESOLUTIONS.map((option) => (
                    <Chip
                      key={option.label}
                      active={minWidth === option.value}
                      onClick={() => setMinWidth(option.value)}
                    >
                      {option.label}
                    </Chip>
                  ))}
                </div>
              </section>

              <section>
                <SectionLabel>Mood</SectionLabel>
                <div className="flex flex-wrap gap-1.5">
                  <Chip
                    active={category === null}
                    onClick={() => setCategory(null)}
                  >
                    Any
                  </Chip>
                  {CATEGORIES.filter((entry) => entry.id !== "all").map((entry) => (
                    <Chip
                      key={entry.id}
                      active={category === entry.id}
                      onClick={() =>
                        setCategory(category === entry.id ? null : entry.id)
                      }
                    >
                      {entry.label}
                    </Chip>
                  ))}
                </div>
              </section>

              <section>
                <SectionLabel>Content purity</SectionLabel>
                <Link
                  to="/settings"
                  onClick={onClose}
                  className="flex items-center gap-3 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3 py-2.5 transition-colors hover:border-white/15 hover:bg-white/[0.055]"
                >
                  <ShieldCheck className="h-4 w-4 shrink-0 text-mist-400" />
                  <span className="flex-1 text-[11px] leading-relaxed text-mist-500">
                    {PURITY_HINT}
                  </span>
                  <span className="shrink-0 text-[11px] font-medium text-mist-300">
                    Open
                  </span>
                </Link>
              </section>
              <section>
                <SectionLabel>Sources</SectionLabel>
                <div className="space-y-1.5">
                  {PROVIDERS.map((provider) => {
                    const active = providers.includes(provider.id);
                    const keyValue = provider.keyField
                      ? settings[provider.keyField]
                      : "";
                    const keyMissing =
                      provider.requiresKey && !keyValue.trim();
                    return (
                      <button
                        key={provider.id}
                        type="button"
                        onClick={() => toggleProvider(provider.id)}
                        aria-pressed={active}
                        className={cn(
                          "flex w-full items-center gap-3 rounded-xl border px-3 py-2.5 text-left transition-all duration-200",
                          active
                            ? "border-white/[0.12] bg-white/[0.06]"
                            : "border-white/[0.06] bg-white/[0.02] hover:border-white/10 hover:bg-white/[0.04]",
                        )}
                      >
                        <span
                          className={cn(
                            "h-6 w-6 shrink-0 rounded-full bg-gradient-to-br ring-1 ring-inset ring-white/20",
                            provider.accent,
                          )}
                        />
                        <span className="min-w-0 flex-1">
                          <span className="block text-[12.5px] font-medium text-mist-200">
                            {provider.name}
                          </span>
                          <span className="flex items-center gap-1 text-[10px] text-mist-600">
                            {keyMissing ? (
                              <>
                                <KeyRound className="h-2.5 w-2.5 text-amber-400/80" />
                                <span className="text-amber-400/80">
                                  Free API key needed · add in Settings
                                </span>
                              </>
                            ) : (
                              <span>{provider.tagline}</span>
                            )}
                          </span>
                        </span>
                        <span
                          className={cn(
                            "grid h-4 w-4 shrink-0 place-items-center rounded-[5px] border transition-colors",
                            active
                              ? "border-accent/60 bg-accent/80"
                              : "border-white/15 bg-white/[0.03]",
                          )}
                        >
                          {active && (
                            <Check
                              className="h-2.5 w-2.5 text-ink-950"
                              strokeWidth={3}
                            />
                          )}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </section>
            </div>

            <div className="flex items-center gap-2 border-t border-white/[0.07] px-5 py-4">
              <Button
                variant="ghost"
                className="flex-1"
                onClick={resetFilters}
              >
                <RotateCcw className="h-3.5 w-3.5" />
                Reset
              </Button>
              <Button variant="primary" className="flex-[2]" onClick={onClose}>
                {isFetching
                  ? "Refining…"
                  : `Show ${resultCount} result${resultCount === 1 ? "" : "s"}`}
              </Button>
            </div>
          </motion.aside>
        </>
      )}
    </AnimatePresence>
  );
}
