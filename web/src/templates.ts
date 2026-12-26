// What a new quadlet begins with. No Svelte here.

import type { Kind } from "./api/types.ts";

export const KINDS: { kind: Kind; label: string }[] = [
  { kind: "container", label: "Container" },
  { kind: "pod", label: "Pod" },
  { kind: "volume", label: "Volume" },
  { kind: "network", label: "Network" },
  { kind: "kube", label: "Kubernetes YAML" },
  { kind: "image", label: "Image" },
  { kind: "build", label: "Image build" },
];

/** Those that have an `Image=`. */
export const HAS_IMAGE: Kind[] = ["container", "image"];

/** The rest is started by whatever needs it. */
export const STARTS: Kind[] = ["container", "pod", "kube"];

/** People also type the ending. */
export function fileName(name: string, kind: Kind): string {
  const stem = name.trim();
  return stem.endsWith(`.${kind}`) ? stem : `${stem}.${kind}`;
}

export function template(kind: Kind, name: string, image: string): string {
  const unit = `[Unit]\nDescription=${name}\n\n`;
  const atBoot = "\n[Install]\nWantedBy=default.target\n";
  switch (kind) {
    case "container":
      return (
        `${unit}[Container]\nImage=${image}\n# PublishPort=8080:80\n# Volume=${name}.volume:/data\n` +
        `\n[Service]\nRestart=always\n${atBoot}`
      );
    case "pod":
      return `${unit}[Pod]\n# PublishPort=8080:80\n${atBoot}`;
    case "kube":
      return `${unit}[Kube]\n# Relative to the folder of this file.\nYaml=${name}.yaml\n${atBoot}`;
    case "volume":
      return "[Volume]\n";
    case "network":
      return "[Network]\n";
    case "image":
      return `[Image]\nImage=${image}\n`;
    case "build":
      return `[Build]\nImageTag=localhost/${name}:latest\n# A folder with a Containerfile, relative to that of this file.\nSetWorkingDirectory=./${name}\n`;
  }
}

/** The section each kind has to have. */
export const SECTION: Record<Kind, string> = {
  container: "Container",
  pod: "Pod",
  volume: "Volume",
  network: "Network",
  kube: "Kube",
  image: "Image",
  build: "Build",
};

export const ENV = "# One NAME=value on each line. Quotes would be part of the value.\n";
