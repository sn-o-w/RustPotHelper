"""Extracts and cross-checks the constants embedded in the original libpot.so (all 4 ABIs)
and writes rust/src/consts.rs.

Usage: python3 tools/extract_constants.py PATH/TO/PotHelper [OUT.rs]
"""
import sys
base = sys.argv[1].rstrip("/") + "/app/src/main/jniLibs"
OUT = sys.argv[2] if len(sys.argv) > 2 else "rust/src/consts.rs"
archs = ["arm64-v8a","armeabi-v7a","x86","x86_64"]
d = {a: open(f"{base}/{a}/libpot.so","rb").read() for a in archs}
x = d["x86_64"]

def varint(buf,pos):
    r=s=0
    while True:
        b=buf[pos];pos+=1
        r|=(b&0x7f)<<s
        if not b&0x80: return r,pos
        s+=7

blob = x[0x10c0:0x10c0+0xec]
pos=0; fields={}
while pos < len(blob):
    tag,pos=varint(blob,pos); ln,pos=varint(blob,pos)
    fields[tag>>3]=blob[pos:pos+ln]; pos+=ln
assert sorted(fields)==[1,2,3], fields.keys()
f4 = x[0x1410:0x1430]
pkg = b"com.google.android.youtube"
assert x.find(pkg+b"\0")>0

consts = {
  "DESCRIPTOR_F5": fields[1],   # 85 bytes  -> Descriptor tag 5
  "TOKEN_DATA":    fields[2],   # 53 bytes  -> returned [2][0]
  "KEYSET":        fields[3],   # 92 bytes  -> returned [0][0]
  "DESCRIPTOR_F4": f4,          # 32 bytes  -> Descriptor tag 4
}
for name,v in consts.items():
    for a in archs:
        assert d[a].find(v)>=0, (name,a)
    print(name, len(v), "present in all 4 ABIs")
for a in archs:
    assert d[a].find(pkg)>=0
print("package string present in all ABIs")

# Tink keyset -> key id + AES key
ks=consts["KEYSET"]
p=0
_,p=varint(ks,p); primary,p=varint(ks,p)
tag,p=varint(ks,p); kl,p=varint(ks,p); key=ks[p:p+kl]
# Key: 1=KeyData(msg) 2=status 3=key_id 4=prefix
q=0; keyid=None; keydata=None
while q<len(key):
    t,q=varint(key,q); fn,wt=t>>3,t&7
    if wt==0:
        v,q=varint(key,q)
        if fn==3: keyid=v
    else:
        l,q=varint(key,q); 
        if fn==1: keydata=key[q:q+l]
        q+=l
# KeyData: 2=value(CipherKey msg)
q=0
while q<len(keydata):
    t,q=varint(keydata,q); fn,wt=t>>3,t&7
    if wt==0: _,q=varint(keydata,q)
    else:
        l,q=varint(keydata,q)
        if fn==2: ck=keydata[q:q+l]
        q+=l
q=0; aes=None
while q<len(ck):
    t,q=varint(ck,q); fn,wt=t>>3,t&7
    if wt==0: _,q=varint(ck,q)
    else:
        l,q=varint(ck,q)
        if fn==3: aes=ck[q:q+l]
        q+=l
print("primary_key_id", primary, "key_id", keyid, "aes", aes.hex(), len(aes))
assert primary==keyid and len(aes)==16

def rs_arr(name, b, doc):
    body=", ".join(f"0x{c:02x}" for c in b)
    lines=[]
    chunk=[f"0x{c:02x}" for c in b]
    rows=[", ".join(chunk[i:i+12]) for i in range(0,len(chunk),12)]
    return f"/// {doc}\npub const {name}: [u8; {len(b)}] = [\n    " + ",\n    ".join(rows) + ",\n];\n"

out = "// Generated from libpot.so (identical in all four ABIs). Do not edit by hand.\n\n"
out += f"/// Tink key id of the embedded AES-GCM key.\npub const KEY_ID: u32 = {keyid};\n\n"
out += rs_arr("KEY", aes, "AES-128-GCM key from the embedded Tink keyset.") + "\n"
out += rs_arr("KEYSET", consts["KEYSET"], "Serialized Tink keyset (kept for tests, not used at runtime).") + "\n"
out += rs_arr("TOKEN_DATA", consts["TOKEN_DATA"], "Opaque blob returned as IntegrityToken field 2.") + "\n"
out += rs_arr("DESCRIPTOR_F4", consts["DESCRIPTOR_F4"], "Descriptor field 4 (fixed 32 byte constant).") + "\n"
out += rs_arr("DESCRIPTOR_F5", consts["DESCRIPTOR_F5"], "Descriptor field 5 (fixed 85 byte blob).") + "\n"
out += 'pub const PACKAGE: &str = "com.google.android.youtube";\n'
open(OUT,"w").write(out)
print("written", OUT, len(out))
