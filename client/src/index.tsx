import { render } from "@solidjs/web";
import App from "./App";
import "./index.css";

const root = document.getElementById("root");
if (!root) throw new Error("root element hilang");

render(() => <App />, root);
