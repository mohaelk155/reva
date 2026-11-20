// i18n de la interfaz sin dependencias: catálogos tipados (en.ts debe tener
// exactamente las claves de es.ts), hook useT(), persistencia en localStorage
// (`reva.lang`) y detección inicial por navigator.language (es* → español).
import { create } from "zustand";
import es from "./es";
import en from "./en";

export type Lang = "es" | "en";
export type Catalog = typeof es;

const catalogs: Record<Lang, Catalog> = { es, en };

// Claves "seccion.clave" a partir del catálogo.
type Leaves<T, P extends string = ""> = {
  [K in keyof T & string]: T[K] extends string ? `${P}${K}` : Leaves<T[K], `${P}${K}.`>;
}[keyof T & string];
export type Key = Leaves<Catalog>;
export type Vars = Record<string, string | number>;

const STORAGE = "reva.lang";

function detect(): Lang {
  try {
    const saved = localStorage.getItem(STORAGE);
    if (saved === "es" || saved === "en") return saved;
  } catch {
    /* almacenamiento no disponible */
  }
  const nav = typeof navigator !== "undefined" ? navigator.language || "" : "";
  return nav.toLowerCase().startsWith("es") ? "es" : "en";
}

interface LangState {
  lang: Lang;
  setLang: (l: Lang) => void;
}

export const useLang = create<LangState>((set) => ({
  lang: detect(),
  setLang: (lang) => {
    try {
      localStorage.setItem(STORAGE, lang);
    } catch {
      /* sin persistencia */
    }
    document.documentElement.lang = lang;
    set({ lang });
  },
}));

function lookup(c: Catalog, key: string): string | undefined {
  let cur: unknown = c;
  for (const part of key.split(".")) {
    if (cur && typeof cur === "object" && part in (cur as Record<string, unknown>)) cur = (cur as Record<string, unknown>)[part];
    else return undefined;
  }
  return typeof cur === "string" ? cur : undefined;
}

function format(s: string, vars?: Vars): string {
  if (!vars) return s;
  return s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m));
}

/** Traducción fuera de componentes (stores, utilidades). */
export function tNow(key: Key, vars?: Vars): string {
  const lang = useLang.getState().lang;
  return format(lookup(catalogs[lang], key) ?? lookup(es, key) ?? key, vars);
}

export type TFn = (key: Key, vars?: Vars) => string;

/** Hook: el componente se vuelve a pintar al cambiar de idioma. */
export function useT(): TFn {
  const lang = useLang((s) => s.lang);
  return (key, vars) => format(lookup(catalogs[lang], key) ?? lookup(es, key) ?? key, vars);
}

export function currentLang(): Lang {
  return useLang.getState().lang;
}
