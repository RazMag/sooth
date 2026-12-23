import "./styles/base.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { session } from "./state/session.svelte.ts";

const target = document.getElementById("app");
if (!target) throw new Error("index.html has no #app");
mount(App, { target });
void session.check();
