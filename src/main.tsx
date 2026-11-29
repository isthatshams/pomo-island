import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./styles.css";

const label = getCurrentWindow().label;
document.documentElement.dataset.window = label;

const Root = React.lazy(() => (label === "island" ? import("./island/Island") : import("./app/App")));

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <React.Suspense fallback={null}>
      <Root />
    </React.Suspense>
  </React.StrictMode>,
);
