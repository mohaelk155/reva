// Si un componente falla, muestra el error en vez de dejar la ventana en blanco.
import { Component, ReactNode } from "react";

export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="p-6 text-[13px] selectable">
        <div className="text-[#ff6b6b] font-semibold mb-2">Error en la interfaz</div>
        <pre className="mono whitespace-pre-wrap text-mut">{`${String(this.state.error)}\n\n${this.state.error.stack ?? ""}`}</pre>
        <button className="btn mt-3" onClick={() => this.setState({ error: null })}>
          Reintentar
        </button>
      </div>
    );
  }
}
