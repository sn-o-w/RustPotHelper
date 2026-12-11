"""Runs the ORIGINAL x86_64 libpot.so (Android build) inside Unicorn with a fake JNIEnv, to obtain
ground-truth outputs of mintMorpheIntegrityTokens for arbitrary inputs.

Needs: pip install unicorn pyelftools. Set LIBPOT_X86_64 to the path of the original library.
"""
import struct, sys, json
from elftools.elf.elffile import ELFFile
from elftools.elf.relocation import RelocationSection
from unicorn import *
from unicorn.x86_const import *

import os
SO = os.environ.get("LIBPOT_X86_64", "PotHelper/app/src/main/jniLibs/x86_64/libpot.so")
ENTRY_SYM = "Java_app_morphe_pot_helper_potokens_PoTokenServiceImpl_mintMorpheIntegrityTokens"
BASE = 0x10000000
STUB = 0x20000000
STUB_SZ = 0x10000
JNIENV = 0x28000000   # JNIEnv struct + vtable
TLS = 0x30000000
STACK = 0x7f000000
STACK_SZ = 0x200000
RETADDR = 0x29000000

class Emu:
    def __init__(self):
        f = open(SO, "rb"); self.elf = ELFFile(f); self.data = open(SO,"rb").read()
        uc = self.uc = Uc(UC_ARCH_X86, UC_MODE_64)
        # map image
        top = 0
        for seg in self.elf.iter_segments():
            if seg['p_type'] == 'PT_LOAD':
                top = max(top, seg['p_vaddr'] + seg['p_memsz'])
        top = (top + 0xfff) & ~0xfff
        uc.mem_map(BASE, top)
        for seg in self.elf.iter_segments():
            if seg['p_type'] == 'PT_LOAD':
                uc.mem_write(BASE + seg['p_vaddr'], self.data[seg['p_offset']:seg['p_offset']+seg['p_filesz']])
        uc.mem_map(STUB, STUB_SZ); uc.mem_map(JNIENV, 0x10000); uc.mem_map(TLS, 0x1000)
        uc.mem_map(STACK, STACK_SZ); uc.mem_map(RETADDR, 0x1000)
        uc.mem_write(TLS + 0x28, struct.pack("<Q", 0x1122334455667788))
        uc.reg_write(UC_X86_REG_FS_BASE, TLS)
        self.stubs = {}; self.next_stub = STUB
        self.heap = {}; self.next_handle = 0x1000
        self.apply_relocs()
        self.setup_jni()
        uc.hook_add(UC_HOOK_CODE, self.on_code, begin=STUB, end=STUB + STUB_SZ)
        self.sym = {s.name: s['st_value'] for s in self.elf.get_section_by_name('.dynsym').iter_symbols()}

    def new_stub(self, name):
        a = self.next_stub; self.next_stub += 16
        self.uc.mem_write(a, b"\xc3" + b"\x90" * 15)
        self.stubs[a] = name
        return a

    def apply_relocs(self):
        dynsym = self.elf.get_section_by_name('.dynsym')
        imports = {}
        for sec in self.elf.iter_sections():
            if not isinstance(sec, RelocationSection): continue
            for r in sec.iter_relocations():
                t = r['r_info_type']; off = BASE + r['r_offset']; add = r['r_addend']
                if t == 8:  # RELATIVE
                    self.uc.mem_write(off, struct.pack("<Q", BASE + add))
                elif t in (1, 6, 7):  # 64, GLOB_DAT, JUMP_SLOT
                    sym = dynsym.get_symbol(r['r_info_sym'])
                    if sym['st_shndx'] == 'SHN_UNDEF':
                        if sym.name not in imports: imports[sym.name] = self.new_stub(sym.name)
                        val = imports[sym.name] + (add if t == 1 else 0)
                    else:
                        val = BASE + sym['st_value'] + (add if t == 1 else 0)
                    self.uc.mem_write(off, struct.pack("<Q", val))
                else:
                    raise Exception(f"reloc type {t}")
        self.imports = imports
        

    def setup_jni(self):
        names = {6:"FindClass", 23:"DeleteLocalRef", 171:"GetArrayLength", 172:"NewObjectArray",
                 174:"SetObjectArrayElement", 176:"NewByteArray", 200:"GetByteArrayRegion", 208:"SetByteArrayRegion"}
        vt = JNIENV + 0x100
        self.uc.mem_write(JNIENV, struct.pack("<Q", vt))
        bad = self.new_stub("JNI_UNIMPLEMENTED")
        for i in range(235):
            tgt = self.new_stub("JNI_" + names[i]) if i in names else bad
            self.uc.mem_write(vt + 8*i, struct.pack("<Q", tgt))

    def handle(self, obj):
        h = self.next_handle; self.next_handle += 8; self.heap[h] = obj; return h

    def rd(self, a, n): return bytes(self.uc.mem_read(a, n))
    def wr(self, a, b): self.uc.mem_write(a, bytes(b))
    def reg(self, r): return self.uc.reg_read(r)

    def on_code(self, uc, address, size, user):
        name = self.stubs.get(address)
        if name is None: return
        a0, a1, a2, a3, a4 = (self.reg(r) for r in (UC_X86_REG_RDI, UC_X86_REG_RSI, UC_X86_REG_RDX, UC_X86_REG_RCX, UC_X86_REG_R8))
        rax = 0
        if name in ("memcpy", "__memcpy_chk"):
            self.wr(a0, self.rd(a1, a2)); rax = a0
        elif name == "memset":
            self.wr(a0, bytes([a1 & 0xff]) * a2); rax = a0
        elif name == "__strncpy_chk2":  # dst, src, n, dst_len, src_len
            src = self.rd(a1, a2)
            end = src.find(b"\0"); src = src[:end] if end >= 0 else src
            self.wr(a0, src + b"\0" * (a2 - len(src))); rax = a0
        elif name == "strlen":
            n = 0
            while self.rd(a0 + n, 1) != b"\0": n += 1
            rax = n
        elif name in ("__cxa_finalize", "__cxa_atexit"): rax = 0
        elif name == "__stack_chk_fail": raise Exception("stack protector tripped")
        elif name == "JNI_FindClass":
            rax = self.handle(("class", self.rd(a1, 8).split(b"\0")[0].decode()))
        elif name == "JNI_DeleteLocalRef": rax = 0
        elif name == "JNI_GetArrayLength":
            o = self.heap[a1]; rax = len(o[1])
        elif name == "JNI_NewByteArray":
            rax = self.handle(("bytes", bytearray(a1)))
        elif name == "JNI_GetByteArrayRegion":
            o = self.heap[a1]; self.wr(a4, o[1][a2:a2 + a3])
        elif name == "JNI_SetByteArrayRegion":
            o = self.heap[a1]; o[1][a2:a2 + a3] = self.rd(a4, a3)
        elif name == "JNI_NewObjectArray":
            rax = self.handle(("objs", [a3] * a1, self.heap[a2][1]))
        elif name == "JNI_SetObjectArrayElement":
            self.heap[a1][1][a2] = a3
        else:
            raise Exception("unimplemented import " + name)
        uc.reg_write(UC_X86_REG_RAX, rax)

    def to_py(self, h):
        o = self.heap[h]
        if o[0] == "bytes": return bytes(o[1])
        if o[0] == "objs": return [self.to_py(x) if x else None for x in o[1]]
        raise Exception(o)

    def mint(self, data: bytes):
        self.heap = {}; self.next_handle = 0x1000
        arr = self.handle(("bytes", bytearray(data)))
        uc = self.uc
        sp = STACK + STACK_SZ - 0x1000
        sp -= 8; uc.mem_write(sp, struct.pack("<Q", RETADDR))
        uc.reg_write(UC_X86_REG_RSP, sp)
        uc.reg_write(UC_X86_REG_RDI, JNIENV); uc.reg_write(UC_X86_REG_RSI, 0x999); uc.reg_write(UC_X86_REG_RDX, arr)
        uc.emu_start(BASE + self.sym[ENTRY_SYM], RETADDR)
        res = uc.reg_read(UC_X86_REG_RAX)
        return self.to_py(res) if res else None

