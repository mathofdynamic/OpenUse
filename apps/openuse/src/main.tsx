import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { api, connect } from "./api";
import { App } from "./App";
import { applyLook } from "./look";
import { Panel } from "./Panel";
import "./styles.css";

await connect();
const snapshot = await api.snapshot();
applyLook(snapshot.look);
const isPanel = location.hash === "#panel";
document.documentElement.classList.toggle("panel-window", isPanel);
createRoot(document.getElementById("root")!).render(<StrictMode>{isPanel ? <Panel start={snapshot} /> : <App start={snapshot} />}</StrictMode>);
// Two frames: the first one lays out, the second one is on screen.
if (!isPanel) requestAnimationFrame(() => requestAnimationFrame(() => void api.ready()));
