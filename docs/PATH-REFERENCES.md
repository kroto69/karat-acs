# Referensi Path TR-069 — Sumber & Kelas Bukti

Tanggal akses sumber: **2026-12-15–16**. Dokumen ini mencatat dari mana
path di `profiles/*.toml` berasal dan seberapa kuat buktinya. Path string
adalah fakta antarmuka perangkat; profil di proyek ini ditulis sendiri,
tidak ada file preset/profil pihak lain yang disalin verbatim.

## Kelas bukti

| Kelas | Arti |
|---|---|
| **A** | Terverifikasi lab/produksi dengan model **dan** firmware disebut |
| **B** | Dipakai preset/provision/kode produksi atau docs, tanpa firmware jelas |
| **C** | Tebakan generik data-model / ekstrapolasi keluarga firmware |

Kelas A/B berarti "sudah ditest orang lain di perangkat mereka", **bukan**
terverifikasi di ONU juragan. Verifikasi live per model/firmware tetap wajib
(Test Path / tree dump), urutan: F670L → F660 → F609 → Huawei → GM220 → CData.

## Lisensi sumber Fajri/AliJaya — hasil verifikasi 2026-12-15 malam

Klaim "lisensinya open source MIT" **tidak terbukti** dari sumbernya langsung:

- README `Yandi/Rust-ACS` (https://forgejo.fajriyandi.com/Yandi/Rust-ACS,
  dibaca penuh 357 baris) tidak menyebut MIT/lisensi sama sekali; pemeriksaan
  awal malam ini juga menemukan tidak ada file `LICENSE`/`COPYING` dan tidak
  ada field `license` di `Cargo.toml`.
- README `alijayanet/TR069-RUST` (https://git.alijaya.com/alijayanet/TR069-RUST,
  dibaca penuh 290 baris) juga tidak menyebut MIT/lisensi sama sekali.
  Sebagai pembanding, repo AliJayaNet lain (mis. `cctv-monitoring`) menulis
  eksplisit "Distributed under the MIT License" di README-nya — TR069-RUST tidak.
- Pencarian `LICENSE`/`Cargo.toml` terindeks di kedua repo: tidak menghasilkan.

Repo publik ≠ otomatis MIT; tanpa pernyataan lisensi, hak cipta penuh ada di
pemiliknya. Karena itu dari kedua repo itu kami hanya mengambil **fakta
path/parameter/model sebagai referensi** (dengan sitasi di bawah), dan profil
SatSet ACS ditulis sendiri. Bila pemiliknya kelak menambahkan LICENSE MIT,
batas ini bisa dilonggarkan dengan atribusi.

## Sumber terkuat

| Sumber | Bukti | URL |
|---|---|---|
| Cepat-Kilat-Teknologi/genieacs-relay + genieacs-stack | Lab nyata ZTE F670L V9.0.10P1N12A, 40/40 endpoint E2E; preset bundle 51 path fleet Indonesia; tes single-band CData FD512XW-R460 | https://github.com/cepat-kilat-teknologi/genieacs-relay/blob/HEAD/CHANGELOG.md · https://github.com/cepat-kilat-teknologi/genieacs-stack/blob/HEAD/CHANGELOG.md |
| alijayanet/TR069-RUST `profiles/indonesian_onts.toml` | Header file mengklaim ekstraksi 39 VirtualParameters server produksi + tambahan model; tanpa model/firmware per path → kelas B, tidak dinaikkan | https://git.alijaya.com/alijayanet/TR069-RUST/src/branch/main/profiles/indonesian_onts.toml |
| Yandi/Rust-ACS | Fork-edit TR069-RUST (dinyatakan di README); daftar vendor lebih panjang (Netlink/Hioso); isi file profilnya tidak terindeks/tidak terbuka sesi ini, jadi path yang dikutip berasal dari file AliJaya | https://forgejo.fajriyandi.com/Yandi/Rust-ACS |
| FreeACS guide | Produksi: password WiFi Huawei vs ZTE F660/F680A, atomisitas fault 9002/9003 | https://freeacs.net/guides/huawei-ont-wifi-password |
| Forum GenieACS | Provision operator Huawei/ZTE/FiberHome/TP-Link per model | https://forum.genieacs.com/t/ont-pon-rx-power/3447 · https://forum.genieacs.com/t/setting-up-genieacs-for-tp-link/2024 |
| Broadband Forum | Data model normatif TR-098/TR-181 | https://cwmp-data-models.broadband-forum.org/tr-098-1-2-0.html · https://cwmp-data-models.broadband-forum.org/tr-181-2-4-0.html |
| safrinnetwork/GACS (via DeepWiki) | Provision ISP Indonesia: auto WiFi per brand, Add WAN | https://deepwiki.com/safrinnetwork/GACS-Ubuntu-22.04/6.2-wifi-auto-provisioning |
| Wiki GenieACS Indonesia | Script config/provision produksi, label redaman F670L | https://wiki.ibm.my.id/index.php?title=GenieACS:_Script_config,_provision_dll |

## Per vendor — path kunci yang dipakai profil

Singkatan: `IGD` = `InternetGatewayDevice`, `W` = `IGD.WANDevice.1`,
`WLAN{i}` = `IGD.LANDevice.1.WLANConfiguration.{i}`.

### ZTE (F670L mayoritas fleet)

| Parameter | Path utama profil | Kelas | Bukti |
|---|---|---|---|
| RX/TX optik | `W.X_ZTE-COM_WANPONInterfaceConfig.RXPower/TXPower` (alt camelCase `RxPower/TxPower`, `X_GponInterfaceConfig`, `X_GponInterafceConfig`, `X_CMCC_EponInterfaceConfig`, `X_CT-COM_*InterfaceConfig.Stats.RxPower`) | **A** F670L; B/C F660/F609 | Lab F670L V9.0.10P1N12A: RX −25.08, TX 2.59 dBm, nilai `xsd:string` dBm desimal langsung. F670L tidak mengekspos pohon CT-COM/HW/Realtek/Device.Optical |
| Suhu/bias/tegangan/status | `…WANPONInterfaceConfig.TransceiverTemperature/BiasCurrent/SupplyVoltage/Status` | A | Suhu °C, bias mA, **tegangan raw milivolt** (3244 → 3.244 V, transform `div1000`) |
| WLAN slot | 1 = 2.4GHz, 5 = 5GHz | A F670L | `used_wlan=[1,5]` di lab relay |
| Password WiFi | `WLAN{i}.KeyPassphrase` | B kuat | FreeACS produksi: F660/F680A hanya punya path ini |
| Admin web | `IGD.X_ZTE-COM_UserInterface.X_ZTE-COM_WebUserInfo.AdminPassword` (alt `IGD.User.1.Password`, `UserInterface.X_ZTE-COM_WebUserInfo.UserPassword`, `X_CMCC_TeleComAccount.Password`) | B | Preset/wiki F680/F690/F670L, tanpa firmware |
| VLAN PPPoE | `…WANPPPConnection.1.X_ZTE-COM_VlanID` | B | Profil AliJayaNet + script forum ZTE |

### Huawei (HG8245H, EG8145V5, HG8145V5, HG824H/A)

| Parameter | Path utama profil | Kelas | Bukti |
|---|---|---|---|
| RX/TX optik | `W.X_GponInterafceConfig.RXPower/TXPower` — ejaan `Interafce` typo CPE, jangan dibetulkan (alt `X_GponInterfaceConfig`, `X_HW_DEBUG.AdminTR069.RxPower/TxPower`, `X_HW_EponInterfaceConfig`, `WANOtherConfig.OpticalPower`) | B | Provision forum untuk E8141A5/EG8145V5; relay extractor HW_DEBUG; profil AliJayaNet memakai `X_GponInterfaceConfig`. Satuan tidak disebut sumber → transform `dbm_auto` |
| Password WiFi | `WLAN{i}.PreSharedKey.1.KeyPassphrase` | B kuat | Forum HG8145V5/HG8245H berhasil; `KeyPassphrase` polos fault 9007 di EG8141A5 |
| VLAN | `…WANIPConnection.1.X_HW_VLAN` (alt PPP) | B | Forum + profil AliJayaNet |
| Admin web | `IGD.UserInterface.X_HW_WebUserInfo.2.Password` (alt `.1`) | B | Konfigurasi operator forum; instance 2 = akun atas |
| Syarat TR-069 | WAN Service List wajib berisi `TR069`, parameter `X_HW_SERVICELIST` (kapital) | B | Docs IXC ACS EG8145V5-V2 + forum |

### FiberHome (HG6243C, HG6145D, AN5506)

| Parameter | Path utama profil | Kelas | Bukti |
|---|---|---|---|
| RX/TX optik | `W.X_FH_GponInterfaceConfig.RXPower/TXPower` (alt `X_FH_EponInterfaceConfig`, `X_GponInterfaceConfig`, `WANOtherConfig`, Realtek) | B | Hanya dari profil AliJayaNet; sumber independen tidak menemukan path optik FiberHome |
| Password WiFi | `WLAN{i}.PreSharedKey.1.KeyPassphrase` | B | Forum HG6143D "WiFi provisioning works" |
| Superuser | `IGD.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword` | B | Forum HG6143D + profil AliJayaNet |
| WAN | PPPoE bisa di `WANConnectionDevice.2` bila ada WAN TR069 terpisah; pembuatan instance PPP bisa "sukses di ACS, tidak tercipta di ONT" | B | Forum HG6245D/HG6143D |

### Nokia/Alcatel (G-140W, G-2425G)

RX/TX `W.X_ALU_COM_GponInterfaceConfig.RXPower/TXPower` (alt `X_ALU-COM_…`,
`X_NOKIA_…`, `Device.Optical.Interface.1.X_ALU-COM_RxPower`) kelas B dari
profil AliJayaNet; manual G-240W-A hanya mengonfirmasi optik dBm bisa dibaca
via TR-069 tanpa menulis path. Password WiFi `PreSharedKey.1.KeyPassphrase`
(virtual parameter komunitas untuk Manufacturer `ALCL`, B). Admin `IGD.User.1.Password` (B).

### CIOT/GM220, GM630, F650, F609V9 — model gelap

**0 mapping publik spesifik** untuk GM220/GM630/F650/Global/F609 dari semua
sumber yang dicari (daftar query di bawah). Yang diketahui: GM220-S V9
chipset ZTE ZXIC ZX279127 menurut komunitas (bukan Realtek), firmware gaya
ZTE `V9.0.10P1T1`, bisa memakai firmware mod F609 — jadi kandidat optik
diurutkan keluarga ZTE dulu (`X_ZTE-COM_WANPONInterfaceConfig`), lalu
`X_CMCC_Gpon/EponInterfaceConfig`, `X_CT-COM_*InterfaceConfig.Stats`,
`X_GponInterfaceConfig`, Realtek. Semua kelas C untuk model target.
Single-band → WLAN hanya slot 1. Admin kandidat
`X_CMCC_TeleComAccount.Password` (B dari profil AliJayaNet).
Manufacturer string Inform GM220/GM630/F650 tidak ditemukan (CIOT/ZICG hanya
terbukti prefiks serial).

### CData (FD512XW, FD511)

FD512XW-R460 single-band terverifikasi lab relay: slot 1–4 = 2.4GHz, tidak
ada 5GHz (kelas A perilaku). Path optik mentah tidak terbukti; kandidat
`X_CMCC_GponInterfaceConfig` → CT-COM Stats → Realtek Stats → `WANOtherConfig`
kelas B/C. FD511: tidak ditemukan path TR-069 apa pun.

### VSOL, TP-Link, Tenda, Hioso, Global

- **VSOL**: path spesifik nihil; kandidat CMCC/CT-COM/Realtek kelas C.
  Global GL-01 adalah rebrand VSOL V2801RGW (Realtek), XP02 MediaTek
  (tanpa kandidat terbukti), Global F670L dual-band mirip ZTE.
- **TP-Link**: Archer C5 terbukti slot **1 = 2.4GHz, 2 = 5GHz** (bukan 5) dan
  password pemegang WPA adalah `WLAN{i}.X_TP_PreSharedKey` (kelas A− forum
  konfigurasi jalan). XC220-G3 path-nya nihil, ekstrapolasi kelas C.
  `WPS.X_TP_PeerPassword` adalah PIN WPS, bukan password WiFi.
- **Tenda, Hioso**: path spesifik nihil di sumber publik; profil TR-098
  generik kelas C. Netlink kemudian dipisah sebagai keluarga Realtek
  (lihat perluasan vendor di bawah).

### Generik TR-098 / TR-181

Path standar Broadband Forum (DeviceInfo, ManagementServer, WAN PPP/IP,
WLAN, Hosts, LANHostConfigManagement) kelas B normatif. Koreksi penting:
optik TR-181 standar adalah `Device.Optical.Interface.{i}.OpticalSignalLevel`
/ `TransmitOpticalLevel` dengan satuan **int dBm/1000** (transform `div1000`),
bukan `Stats.RxPower`. Admin password tidak ada path standarnya di TR-098 —
selalu ekstensi vendor.

## Perluasan vendor 2026-12-16 — 14 profil baru, total 26

Pencarian GitHub/GitLab/forum/docs menemukan koreksi penting: Raisecom dan
BDCOM di README AliJayaNet **bukan profil khusus**, melainkan masuk kelompok
“Generic TR-098 / TR-181”. Jadi tidak ada path vendor-spesifik yang bisa
diambil dari sana. Profil baru hanya dibuat bila ada path spesifik, identitas
Inform/match yang cukup jelas, atau relevansi pasaran Indonesia yang nyata.
Profil match/label tidak boleh dibaca sebagai mapping terverifikasi.

| Profil | Match/model | Parameter khas / delta | Kelas | Sumber terkuat |
|---|---|---|---|---|
| MikroTik RouterOS | Manufacturer `MikroTik`, hAP/RB/CCR/CRS/CHR | TR-181; `X_MIKROTIK_SystemIdentity`, `X_MIKROTIK_ArchName`, WiFi associated count; RX/TX dimatikan | B; PPP/KeyPassphrase C | https://manual.mikrotik.com/docs/7.25/management-tools/tr-069/ |
| Zyxel TR-181 | `Zyxel`, EX33/EX35/VMG/PMG/PX33/DX33/NR5103 | Optik standar TR-181, `X_ZYXEL_System_Info.Contact`; TrustDomain object belum diekspos | B | https://forum.genieacs.com/t/pushing-specific-parameters-value/2111 · https://spdl.zyxel.com/VMG4927-B50A/datasheet/VMG4927-B50A_4.pdf |
| Realtek XPON | Manufacturer `Realtek`/Syrotech/OptiLink, V2802/V2804/HG323/SY-GPON | Optik CMCC/CT-COM/Realtek Stats, admin CMCC/CT-COM/CU | A identitas Realtek V2802DAC/V2804AX; path B/C | https://central-ixcacs.ixcsoft.com.br/en/documentacao/lista%20de%20dispositivos%20homologados.html · https://github.com/cepat-kilat-teknologi/genieacs-relay/blob/HEAD/CHANGELOG.md |
| HSGQ | `HSGQ`, X130W/X110WC/X410/X411/G02ID | Mewarisi Realtek XPON; path khas nihil | A identitas HSGQ_F881, B pasar, path C | https://central-ixcacs.ixcsoft.com.br/en/documentacao/lista%20de%20dispositivos%20homologados.html |
| Netlink | `Netlink`, HG323/HG3221D/V2802DAC | Mewarisi Realtek XPON; dipisah dari Hioso | B keluarga, path C | https://netlinkict.com/blog/netlink-gpon-ont-2ge-1pots-ac-wifi-hg323dac/ |
| BDCOM | `BDCOM`, GP1702/GP1704/GP1705/GP1706/P1501 | `X_RTK_ServiceType`, `X_RTK_IGMPProxy`; tanpa VLAN standar | B path X_RTK, C optik/match | https://forum.genieacs.com/t/vlan-provisioning/5500 · https://deviwiki.com/wiki/BDCOM_GP1704-4F-E |
| Raisecom | `Raisecom`, HT803/HT806 | Match/label saja di atas generik; chipset/path nihil | B relevansi/TR-069, C path | https://www.raisecom.com/?post_type=products&page_id=47913 |
| Global | `Global`, GL-01/XP02/F670L | Mewarisi Realtek XPON; F670L model saja tetap ZTE | B pasar/GL-01, C path | Catatan vendor/pasar Indonesia pada riset 2026-12-16 |
| Skyworth | `Skyworth`, SK-D748/GN630V/GN640V/GN543V | Match/label saja; EcoNet optik nihil | B pasar/model, C path | https://en.skyworthdigital.com/products-detail/ProId/79.html |
| Calix | OUI `487746`, 844E/844G/854G/813G/GS422 | User.2 admin, remote access, Radio.2 MU-MIMO; quirk discovery | B, satu path A terbatas | https://forum.genieacs.com/t/calix-and-genieacs-basic-operations/6720 · https://forum.genieacs.com/t/genieacs-not-querying-non-reported-parameters/3135 |
| SmartRG/Adtran legacy | OUI `3C9066`/`00236A`, SR360–SR555 | Origin, Broadcom ifname/support password/ACL; bukan SDG SmartOS | B, identitas/kampanye firmware A terbatas | https://forum.genieacs.com/t/massive-firmware-upgrade/797 · https://kb.smartrg.com/DM_KnowledgeBase/Content/Scripting_Guide/10_TR-069_functions.htm |
| DZS/Zhone | `DZS`/`Zhone`, HX2466GN/zNID/242xA1 | PPPoE username `X_ZHONE_COM_PPPoEConfig`; quirk NextLevel | B | https://forum.genieacs.com/t/problem-setting-pppoe-on-ont-zhone/6738 · https://forum.genieacs.com/t/patch-for-dzs-hx2466gn-returning-empty-getparameternamesresponse-with-nextlevel-true/7375 |
| Comtrend | Manufacturer `Comtrend` | ACL `X_COMTREND_COM_AccessibleIPAddress.Enable` | B terbatas | https://forum.genieacs.com/t/pushing-specific-parameters-value/2111 |
| Teltonika | OUI `001E42`, RUT/DAP140 | Subset TR-181, operator/conn state/RSSI/RSRP/RSRQ/SINR; optik dimatikan | B docs vendor | https://wiki.teltonika-networks.com/view/RUTX09_TR-069 · https://wiki.teltonika-networks.com/view/DAP140_TR-069 |

Catatan delta penting:

- **BDCOM:** GP1704-4F-E memakai Realtek RTL9603. Forum produksi membuktikan
  `X_RTK_*`, tetapi optik tetap nihil. VLAN tidak ada di tree standar dan
  hanya tersedia lewat custom firmware; WAN TR-069 bisa di instance 0 dan
  PPPoE bergantung pre-config OLT.
- **Raisecom:** HT803G-WS2 nyata di Indonesia (ICON+/pasar bekas), tetapi
  manufacturer string, chipset, optik, WLAN slot, hosts, dan admin semuanya
  nihil. Tree dump HT803G-WS2 adalah prioritas berikutnya.
- **Realtek/Netlink/HSGQ:** unit bermerek VSOL/Netlink/Syrotech dapat Inform
  sebagai manufacturer `Realtek`. Hioso terutama merek OLT, bukan manufacturer
  ONU yang terbukti; karena itu Netlink dipisah dan Hioso tetap generik.
- **MikroTik/Teltonika:** router, bukan ONU. RX/TX optik sengaja tombstone
  agar core tidak meminta path yang tidak relevan. Download `.alter`
  MikroTik adalah eksekusi script RouterOS dan tidak diekspos sebagai edit
  parameter biasa.
- **Calix/DZS discovery:** `GetParameterNames` dapat menyembunyikan subtree
  (Calix) atau mengembalikan kosong untuk `NextLevel=true` (DZS HX2466GN),
  padahal query langsung/`NextLevel=false` bekerja. Ini catatan quirk;
  fallback discovery khusus belum diimplementasikan sebagai logika vendor.

### Dicari tetapi tidak ditambah profil khusus

| Vendor/keluarga | Alasan |
|---|---|
| Technicolor/Thomson, Sagemcom, Sercomm, Arcadyan, Askey | Relevansi ONU Indonesia rendah/nihil dan path spesifik nihil; generic sesuai Inform |
| Dasan (beda dari DZS/Zhone) | Jejak historis Moratelindo, tetapi Inform/path/optik nihil; tunggu tree dump |
| Adtran SDG SmartOS | TR-069 dinyatakan, root/path/Inform nihil; jangan campur SmartRG legacy |
| Hitron, Ubee, Arris | DOCSIS/global; Hitron/Ubee path nihil, Arris NVG hanya alias generic TR-098 |
| Cisco, Juniper | Cisco ISR/voice bukan profil ONU residensial; Juniper CWMP CPE nihil |
| D-Link | ONU DPN bukan pasaran Indonesia terbukti; satu path WiFi forum lemah, cukup generic + catatan |
| SNR, OptiLink terpisah, Syrotech terpisah, Digisol, GX/Genexis, Alphion, Tejas, DBC/SaiNXT, Sharp Vision | Pasar Rusia/India, path publik nihil; Syrotech/OptiLink sudah alias Realtek XPON |
| Mercusys | XC220-G3/G3v terbukti TP-Link, bukan manufacturer Mercusys terpisah |
| Ruijie/Reyee, Xiaomi, Ubiquiti UFiber, AVM, DrayTek, Pace/2Wire, BEC, AudioCodes | Inform/path ONU yang dapat dikutip nihil atau bukan ONU ISP |
| Econet/MediaTek/Airoha, HiSilicon, Broadcom sebagai profil chipset | Tidak ada path optik ekstensi chipset yang terbukti. Broadcom hanya ekstensi non-optik; HiSilicon/Econet cukup alias model/generic sampai tree dump |
| Jolink | Hanya terbukti sebagai OLT auto-learn, bukan manufacturer ONU |
| Zimmlink, GGCLink, KingType, Think, Shoreline, FHTC/FHTT | Identitas/pasar sebagian ada, path khas nihil; generic/alias model bila unit muncul |

## Satuan optik & transform `dbm_auto`

Satuan per leaf vendor tidak seragam: F670L dBm desimal string, TR-181
dBm/1000, sebagian vendor per-seratus dBm, sebagian 0.1 µW SFF-8472.
Profil TR-098 memakai transform `dbm_auto`: nilai −50..+10 dibaca dBm
langsung (TX +2.59 aman), ≤ −50 dibagi 100, > 10 dikonversi dari 0.1 µW
(`dBm = 10·log10(v·10⁻⁴)`). Heuristik magnitudo ini sekeluarga dengan
normalisasi di TR069-RUST, ditulis ulang dengan penjagaan TX positif kecil.

## Jebakan teruji

1. **Fault 9007 `PeriodicInformTime` (A, F670L):** menulis angka ms-epoch
   ditolak CPE yang mengharapkan `xsd:dateTime`; `SetParameterValues`
   atomik → sibling write (kredensial ConnectionRequest) ikut rollback.
   SatSet ACS tidak menulis `PeriodicInformTime`.
2. **Atomisitas password WiFi (B, FreeACS):** menulis dua path passphrase
   sekaligus → Huawei 63/70 fault 9002, ZTE fault 9003/9005, SSID ikut
   hilang. Profil memilih satu path utama per vendor.
3. **Password terbaca kosong ≠ kosong** (spec TR-069): jangan refresh
   berkala lalu menimpa cache dengan string kosong.
4. **Instance WAN/slot WLAN tidak universal:** PPPoE bisa di
   `WANConnectionDevice.1` atau `.2`; slot 5GHz bisa 5 (ZTE/Huawei) atau
   2 (TP-Link Archer) atau tidak ada (single-band).
5. **WAN Service List Huawei** tanpa `TR069` → tidak terkelola ACS.
6. **GenieACS hanya menyimpan subtree yang dideklarasikan preset** — path
   tidak muncul di tree GenieACS bukan bukti CPE tidak punya path itu.

## Pencarian yang tidak menghasilkan (2026-12-15)

Model gelap dicari dengan 35 query (GitHub code/preset, forum GenieACS,
docs/manual, blog ISP Indonesia), antara lain: `GM220-S TR-069 CWMP
InternetGatewayDevice GenieACS`, `"GM220" GenieACS forum`,
`site:forum.genieacs.com GM220 OR F609`, `ZTE F609 TR-069 WLANConfiguration
GenieACS`, `ONU Global XPON TR-069 GenieACS Indonesia`, `"GM630" OR "F650"
ONU TR-069 CWMP`, `"X_Realtek_EponInterfaceConfig" RXPower`,
`CIOT GM220-S manufacturer ProductClass`, `"GL-01" ONU Global firmware`,
`"XP02" ONU Global V2804N-Z MediaTek TR-069`. Hasilnya: identitas
model/chipset saja, tanpa path/manufacturer string spesifik.
Juga nihil: optik FiberHome dari sumber independen, path VSOL/Tenda/
Hioso/Nokia spesifik, admin password Tenda/VSOL/CData, slot 5GHz
HG8245H, satuan optik Huawei `X_GponInterafceConfig`.

Yang masih gelap total hanya bisa ditutup tree dump / GetParameterNames
dari unit live per model+firmware.

## WAN write (Create WAN) — riset 2026-12-16

Bagian ini mencatat parameter write dan urutan AddObject→Set untuk
wizard Create WAN. Kelas bukti sama: A terverifikasi perangkat
asli/standar normatif, B kode publik/forum yang dilaporkan bekerja,
C anekdot/inferensi. **Belum ada yang terverifikasi di ONU juragan**;
bukti akhir tetap satu F670L asli.

### Temuan sumber yang diminta juragan

- **AliJayaNet TR069-RUST** adalah sumber urutan CWMP paling lengkap
  yang ditemukan (B): cek `WANConnectionDevice.{wcd}` ada atau tidak;
  bila belum, AddObject `...WANConnectionDevice.` lalu AddObject child
  `WANPPPConnection`/`WANIPConnection`, placeholder diganti
  InstanceNumber hasil AddObject; bila WCD sudah ada, AddObject child
  saja. Leaf dideteksi dari pohon device agar tidak mengirim leaf
  tebakan. Urutan leaf dalam satu SPV: VLAN/LinkConfig → Enable →
  ConnectionType → NATEnabled (routed) → ServiceList →
  Username/Password → binding → DHCPEnable. Tanpa Name/MaxMRU, tanpa
  reboot. Sumber:
  https://git.alijaya.com/alijayanet/TR069-RUST/raw/branch/main/src/api/mod.rs
- **Rust-ACS Fajriyandi** adalah fork/edit TR069-RUST. Awalnya hanya
  README + screenshot yang terbaca (2026-12-16). **Pembacaan kode
  2026-12-19** dari repo GitHub publik `fajriyandi/Rust-ACS`
  (`src/api/mod.rs` add_wan_config, `src/cwmp/mod.rs`,
  `web/js/pages/device/tabs/wan.js`) memverifikasi perilakunya
  (kelas B): cek cache WCD, AddObject WCD/child, satu SPV semua
  field dengan Enable di tengah, tanpa rollback, tanpa guard WAN
  TR069. Dua ide perilakunya diadopsi clean-room ke Karat
  2026-12-19 (fakta perilaku saja, kode tidak disalin; lisensi repo
  mereka tetap tidak ada): (1) deteksi leaf ServiceList/binding/
  VLAN dari cache parameter device (CT-COM/ZTE-COM/HW/FH/CMCC),
  fallback profil; (2) VLAN CT-COM level WANConnectionDevice untuk
  ZTE F460/F609 di bawah. Enable terakhir + rollback + guard TR069
  Karat dipertahankan, tidak mengikuti urutan mereka.
- **Safrinnetwork GACS `Add_Wan`** hanya catatan isian UI (Conn Mode,
  Service List, binding), bukan provision (B):
  https://github.com/safrinnetwork/GACS-Ubuntu-22.04/blob/21eaf5fe/Add_Wan
  Dashboard-nya membangun path AddObject tapi tidak pernah mengirimnya,
  langsung SPV ke instance tebakan — pola anti-pattern yang tidak diikuti:
  https://github.com/safrinnetwork/GACS-Dashboard/blob/main/api/add-wan-config.php
- **Cepat-Kilat genieacs-relay** tidak punya endpoint create WAN;
  verifikasi F670L V9.0.10P1N12A-nya untuk endpoint baca/tulis
  kredensial, bukan create (A untuk fakta kodenya):
  https://github.com/cepat-kilat-teknologi/genieacs-relay/blob/HEAD/API_REFERENCE.md
- Wiki GenieACS Indonesia dan FreeACS tidak memuat resep AddObject WAN.

### Topologi instance (B)

Dua topologi nyata, jangan diasumsikan satu:

- **ZTE/keluarga CT-COM**: satu `WANConnectionDevice.1`, banyak child
  `WANPPPConnection.1..n`. Default wizard ZTE/F670L: tambah koneksi
  di WCD.1.
- **Huawei/FiberHome**: banyak `WANConnectionDevice.{n}`, tiap WAN
  satu child `.1` (manual HG8245: Add WCD → Add child → isi leaf).
  Default wizard Huawei/FiberHome: WCD baru.
- Forum Huawei 8141A5 dan manual: https://forum.genieacs.com/t/how-to-create-a-second-instance/1223

Instance baru ditemukan dari `InstanceNumber` di AddObjectResponse
(CWMP normatif, A) — SatSet menangkapnya langsung, beda dengan NBI
GenieACS yang tidak mengembalikannya sehingga forum menyarankan
refresh+diff: https://forum.genieacs.com/t/genieacs-api-addobject-doesnt-return-instance-id/361

### Leaf standar TR-098 (A) dan nilai produksi (B)

Basis `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{wcd}.WANPPPConnection.{i}`
atau `...WANIPConnection.{i}`:
https://cwmp-data-models.broadband-forum.org/tr-098-1-4-0.html

`Enable`, `Name` (pola produksi `{n}_INTERNET_R_VID_{vlan}`),
`ConnectionType` (`IP_Routed` routed — termasuk PPP routed di wire;
`PPPoE_Routed` adalah label UI; bridge `PPPoE_Bridged`/`IP_Bridged`),
`NATEnabled`, `Username`/`Password` (PPP), `MaxMRUSize` (1492 umum),
`MaxMTUSize` (IP), `AddressingType` (`DHCP`/`Static`),
`ExternalIPAddress`/`SubnetMask`/`DefaultGateway` (Static),
`DNSServers` koma. Contoh static forum: AddressingType → IP →
Enable terakhir (B):
https://forum.genieacs.com/t/cant-create-wanip-connection/505/2

### Leaf vendor: VLAN, service list, binding

| Vendor | ServiceList | VLAN | Binding | Kelas |
|---|---|---|---|---|
| ZTE F670L/F660 | `X_ZTE-COM_ServiceList` | `X_ZTE-COM_VlanID` | `X_ZTE-COM_LanInterface` | B |
| ZTE F460/F609 (CT-COM) | `X_CT-COM_ServiceList` | `WANConnectionDevice.{i}.X_CT-COM_WANGponLinkConfig` (F460) / `X_CT-COM_WANEponLinkConfig` (F609): `Enable`+`Mode=2`+`VLANIDMark` (+`802-1pMark`) | `X_CT-COM_LanInterface` | B |
| Huawei | `X_HW_SERVICELIST` | `X_HW_VLAN` | `X_HW_LANBIND.{Lan1..4,SSID1,SSID5}Enable`=1 | B |
| FiberHome | `X_FH_ServiceList` | `X_FH_VLAN` (varian `X_FH_VLANID`, `VLANEnable`+`VLANId` juga teramati) | `X_FH_LanInterface` | B/C |
| CIOT/GM220 | `X_CMCC_ServiceList` (fallback) | `X_CT-COM_VlanID`/`X_CMCC_VLANIDMark` + mode | `X_CMCC_LanInterface` | B/C |
| CData/Global | belum terbukti | belum terbukti | belum terbukti | C |

Sumber: deteksi leaf + fallback AliJayaNet `mod.rs` (B), pembacaan
kode Fajri 2026-12-19 (B, lihat di atas), contoh link-config
`Enable=true, Mode=2, VLANIDMark=400` dokumentasi HALNy
https://halny.com/knowledge-base/tr-069/ (B), agent
CIOT/GM220 (B)
https://git.alijaya.com/alijayanet/genieacs-multitab-mod/raw/commit/3339a30569f9408436347cb350a4a7eb439c04da/agent.py,
forum EG8145 (B) https://forum.genieacs.com/t/refactoring-provisioning-script/5653.
Prioritas 802.1p: Huawei `X_HW_PRI` (B), ZTE `X_ZTE-COM_8021P` hanya
contoh key forum (C) — wizard hanya mengirimnya bila user mengisi.

Nilai service list teramati: `INTERNET`, `TR069,INTERNET`, `OTHER`,
`VOIP`. Minimal satu WAN harus memuat `TR069` (B, Safrin).
Binding: daftar path penuh dipisah koma tanpa spasi
(`...LANEthernetInterfaceConfig.1,...WLANConfiguration.1`).
**Quirk F670L (B)**: binding menyertakan path WAN itu sendiri di
daftar (Safrin kolom Wan Interface; AliJaya prepend base path).

### Urutan yang dipakai SatSet dan alasannya

1. Probe/daftar dulu (whitelist atau discovery subtree) — tentukan
   topologi dan WAN TR069 yang ada. (B)
2. AddObject WCD bila perlu → AddObject child PPP/IP → tangkap
   InstanceNumber. (B AliJaya/manual Huawei; A CWMP)
3. SPV batch-1: Enable=0, ConnectionType, Name, NAT, ServiceList,
   VLAN, prioritas bila diisi, binding, Username/Password atau
   AddressingType+static/DNS, MTU/MRU. Leaf ServiceList/binding/
   VLAN/prioritas diambil dari deteksi cache device dulu, fallback
   registry profil; wizard menampilkan leaf + sumbernya. Untuk
   F460/F609 (atau link-config CT-COM terdeteksi di cache),
   `Enable+Mode=2+VLANIDMark` (+`802-1pMark` bila prioritas diisi)
   level WANConnectionDevice ditulis di batch ini, sebelum Enable
   WAN terakhir; leaf VLAN koneksi hanya ditulis bila terdeteksi di
   cache. Satu leaf invalid menggagalkan batch atomik — kegagalan
   tampil per langkah, bukan diam-diam.
4. SPV batch-2: Enable=1 terakhir. Bukti campuran: kode AliJaya
   Enable di awal satu batch (B); saran grup GenieACS Indonesia untuk
   F670 fault: isi Conn Mode→Name→Enable terakhir (C)
   https://www.facebook.com/groups/1343063416913944/permalink/1528560991697518/
   Enable terakhir dipilih sebagai urutan aman.
5. Verifikasi baca balik Enable/Name/ConnectionType/Status/IP/
   Username/VLAN/ServiceList. Tanpa reboot: tidak ada sumber yang
   mewajibkan reboot sesudah create WAN (B).

### Quirk FiberHome (C, laporan gagal)

HG6143D/HG6245D: AddObject/declare tampak sukses di ACS tetapi
`WANPPPConnection` tidak tercipta di ONT, atau objek tidak writable:
https://forum.genieacs.com/t/the-issue-is-with-the-pppoe-provisioning-on-the-fiberhome-hg6143d-device/7384
dan https://forum.genieacs.com/t/wan-ppp-instances/5939
Sebagian mungkin bug script (declare `{path:1}` lalu mengasumsikan
`.2`). SatSet tidak mengasumsikan instance dan memverifikasi baca
balik, tetapi apakah firmware mengunci AddObject hanya bisa
dipastikan dari unit asli.
