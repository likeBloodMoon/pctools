import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";

export default defineConfig({
  site: "https://pctools-docs.vercel.app",
  integrations: [
    starlight({
      title: "PC Tools",
      description: "Windows maintenance and diagnostics in one small native app.",
      logo: { src: "./src/assets/logo.svg" },
      favicon: "/favicon.svg",
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/likeBloodMoon/pctools" }],
      customCss: [
        "@fontsource-variable/atkinson-hyperlegible-next",
        "@fontsource-variable/atkinson-hyperlegible-mono",
        "./src/styles/theme.css",
      ],
      // Plain code boxes that wrap long lines, so phones need no sideways scrolling.
      expressiveCode: { defaultProps: { wrap: true, frame: "code" } },
      components: {
        Hero: "./src/components/Hero.astro",
        SiteTitle: "./src/components/SiteTitle.astro",
        Footer: "./src/components/Footer.astro",
      },
      head: [{ tag: "script", attrs: { src: "/zoom.js", defer: true } }],
      lastUpdated: false,
      sidebar: [
        { label: "Start", items: ["download", "pages", "safety"] },
        {
          label: "Using PC Tools",
          items: ["diagnose", "storage", "cleanup", "network", "tweaks", "repair", "software", "history", "technician"],
        },
        { label: "Scripts", items: ["command-line", { label: "JSON for scripts", slug: "json" }] },
        { label: "Project", items: ["roadmap", "changelog", "building", "releasing", "security"] },
      ],
    }),
  ],
});
