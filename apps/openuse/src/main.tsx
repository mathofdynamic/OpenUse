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
// A hidden page is never painted, so waiting for a frame would wait for ever.
if (!isPanel) setTimeout(() => void api.ready(), 60);
