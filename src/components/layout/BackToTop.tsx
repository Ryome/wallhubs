import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ArrowUp } from "lucide-react";
import { useLocation } from "react-router-dom";
import { cn } from "@/lib/utils";
import { useDownloadStore } from "@/stores/use-download-store";

export function BackToTop() {
  const [visible, setVisible] = useState(false);
  const location = useLocation();
  const hasTasks = useDownloadStore((state) => state.tasks.length > 0);

  useEffect(() => {
    const onScroll = () => setVisible(window.scrollY > 600);
    onScroll();
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  const downloadPanelVisible = hasTasks && location.pathname !== "/downloads";

  return (
    <AnimatePresence>
      {visible && (
        <motion.button
          initial={{ opacity: 0, y: 12, scale: 0.9 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: 12, scale: 0.9 }}
          transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
          onClick={() => window.scrollTo({ top: 0, behavior: "smooth" })}
          aria-label="Back to top"
          title="Back to top"
          className={cn(
            "glass-strong fixed right-4 z-40 grid h-11 w-11 place-items-center rounded-2xl text-mist-200",
            "transition-colors hover:border-white/20 hover:text-white",
            "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60",
            downloadPanelVisible
              ? "hidden sm:grid sm:bottom-6 sm:right-[404px]"
              : "bottom-24 sm:bottom-6 sm:right-5",
          )}
        >
          <ArrowUp className="h-[18px] w-[18px]" strokeWidth={2} />
        </motion.button>
      )}
    </AnimatePresence>
  );
}
