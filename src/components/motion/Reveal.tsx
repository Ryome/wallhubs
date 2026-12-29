import type { ReactNode } from "react";
import { motion } from "framer-motion";
import { useSettingsStore } from "@/stores/use-settings-store";

interface RevealProps {
  children: ReactNode;
  className?: string;
  id?: string;
  delay?: number;
  y?: number;
}

/** Fades and lifts a block into view the first time it enters the viewport. */
export function Reveal({
  children,
  className,
  id,
  delay = 0,
  y = 22,
}: RevealProps) {
  const reduceMotion = useSettingsStore((state) => state.settings.reduceMotion);

  if (reduceMotion) {
    return (
      <div id={id} className={className}>
        {children}
      </div>
    );
  }

  return (
    <motion.div
      id={id}
      initial={{ opacity: 0, y }}
      whileInView={{ opacity: 1, y: 0 }}
      viewport={{ once: true, amount: 0.1, margin: "0px 0px -40px 0px" }}
      transition={{ duration: 0.55, delay, ease: [0.22, 1, 0.36, 1] }}
      className={className}
    >
      {children}
    </motion.div>
  );
}
