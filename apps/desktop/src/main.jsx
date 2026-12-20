import React from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/manrope";
import "@fontsource-variable/jetbrains-mono";
import "@xyflow/react/dist/style.css";
import "./theme.css";
import "./styles.css";
import "./terminal.css";
import App from "./App";

createRoot(document.getElementById("root")).render(<App />);
