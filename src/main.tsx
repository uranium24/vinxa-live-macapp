import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import App from "./App";
import Overlay from "./components/Overlay";

function getWindowLabel(): string {
  try {
    return getCurrentWebviewWindow().label;
  } catch {
    return "main";
  }
}

class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { error: Error | null }
> {
  constructor(props: { children: React.ReactNode }) {
    super(props);
    this.state = { error: null };
  }

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div
          style={{
            padding: "24px",
            fontFamily: "system-ui, sans-serif",
            color: "#fca5a5",
            backgroundColor: "#111827",
            minHeight: "100vh",
          }}
        >
          <h2 style={{ marginTop: 0 }}>Vinxa Live encountered a UI error</h2>
          <pre style={{ whiteSpace: "pre-wrap", color: "#e5e7eb" }}>
            {this.state.error.message}
          </pre>
        </div>
      );
    }
    return this.props.children;
  }
}

const isOverlay = getWindowLabel() === "overlay";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>{isOverlay ? <Overlay /> : <App />}</ErrorBoundary>
  </React.StrictMode>,
);
