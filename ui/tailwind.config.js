/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        bg: "#0e1015",
        panel: "#151922",
        panel2: "#1b202b",
        line: "#262c39",
        fg: "#d7dce5",
        mut: "#7c869a",
        acc: "#5aa2ff",
        mn: "#c792ea",
        cm: "#7fd18b",
        str: "#e8c07d",
        warn: "#f0a35e",
      },
      fontFamily: {
        mono: ["JetBrains Mono", "Cascadia Code", "SF Mono", "Menlo", "Consolas", "ui-monospace", "monospace"],
      },
    },
  },
  plugins: [],
};
