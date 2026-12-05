import { useEffect, useState } from "react";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import type { Module } from "../lib/types";
import { Modal } from "./Modal";
import { Button, Input, Label, cx } from "./ui";

const COLORS = ["#6366f1", "#ec4899", "#22c55e", "#f59e0b", "#06b6d4", "#a855f7", "#ef4444", "#84cc16"];

export function ModuleFormModal({ open, onClose, module }: { open: boolean; onClose: () => void; module?: Module | null }) {
  const { bumpData, toast, toastError, setActiveModuleId } = useApp();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [color, setColor] = useState(COLORS[0]);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) {
      setName(module?.name ?? "");
      setDescription(module?.description ?? "");
      setColor(module?.color ?? COLORS[Math.floor(Math.random() * COLORS.length)]);
    }
  }, [open, module]);

  const save = async () => {
    setSaving(true);
    try {
      const input = { name, description, color };
      if (module) {
        await api.updateModule(module.id, input);
        toast("Módulo actualizado");
      } else {
        const m = await api.createModule(input);
        setActiveModuleId(m.id);
        toast(`Módulo «${m.name}» creado`);
      }
      bumpData();
      onClose();
    } catch (e) {
      toastError(e);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={module ? "Editar módulo" : "Nuevo módulo"}
      width="max-w-md"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancelar
          </Button>
          <Button variant="primary" onClick={save} loading={saving} disabled={!name.trim()}>
            Guardar
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div>
          <Label>Nombre</Label>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Ej. Sistemas de Gestión Empresarial" onKeyDown={(e) => e.key === "Enter" && name.trim() && save()} />
        </div>
        <div>
          <Label>Descripción</Label>
          <Input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Temas principales del módulo" />
        </div>
        <div>
          <Label>Color</Label>
          <div className="flex gap-2">
            {COLORS.map((c) => (
              <button
                key={c}
                onClick={() => setColor(c)}
                className={cx("size-7 rounded-full border-2 transition-transform cursor-pointer", color === c ? "scale-110 border-white" : "border-transparent")}
                style={{ background: c }}
                aria-label={`Color ${c}`}
              />
            ))}
          </div>
        </div>
      </div>
    </Modal>
  );
}
