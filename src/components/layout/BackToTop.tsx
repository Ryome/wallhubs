import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ArrowUp } from "lucide-react";
import { useSettingsStore } from "@/stores/use-settings-store";

export function BackToTop() {
  const [visible, setVisible] = useState(false);
  const reduceMotion = useSettingsStore((state) => state.settings.reduceMotion);

  useEffect(() => {
    const onScroll = () => setVisible(window.scrollY > 600);
    onScroll();
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  return (
    <div className="pointer-events-none fixed left-2 top-1/2 z-40 -translate-y-1/2 sm:left-4">
      <AnimatePresence>
        {visible && (
          <motion.button
            initial={{ opacity: 0, x: -18, scale: 0.88 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: -18, scale: 0.88 }}
            whileTap={{ scale: 0.9 }}
            transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
            onClick={() =>
              window.scrollTo({
                top: 0,
                behavior: reduceMotion ? "auto" : "smooth",
              })
            }
            aria-label="Back to top"
            title="Back to top"
            className="pointer-events-auto grid h-11 w-11 place-items-center rounded-2xl bg-mint text-ink-950 shadow-[0_14px_34px_-10px_rgba(134,231,201,0.75)] ring-1 ring-white/25 transition-colors hover:bg-[#a4f1d9] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-mint/70 focus-visible:ring-offset-2 focus-visible:ring-offset-ink-950"
          >
            <ArrowUp className="h-[18px] w-[18px]" strokeWidth={2.4} />
          </motion.button>
        )}
      </AnimatePresence>
    </div>
  );
}
