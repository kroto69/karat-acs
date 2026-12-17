# Profil Vendor

Profil bawaan ada di `profiles/*.toml`, di-seed ke database saat first-run.
Sesudah itu **database yang berkuasa** (edit dari dashboard); file TOML untuk
seed/import/export/reload. Cara tambah vendor & parameter: [CUSTOMIZE.md](CUSTOMIZE.md).

| File | Isi |
|---|---|
| `generic-tr098.toml` | Fallback TR-098 lengkap: summary, optik generik, WAN PPPoE/IP, WLAN 1+5, LAN/DHCP, hosts, management |
| `generic-tr181.toml` | Fallback TR-181 (`Device.*`) |
| `zte.toml` | F670L/F660/F609 — optik `X_ZTE-COM_WANPONInterfaceConfig`, admin password path |
| `huawei.toml` | HG824H/A, HG8245H, EG8145V5 — optik `X_HW_DEBUG`, VLAN `X_HW_VLAN` |
| `fiberhome.toml` | HG6243C/HG6145D |
| `nokia.toml` | G-140W/G-2425G |
| `ciot-gm220.toml` | GM220/GM630 — mapping publik nyaris nol, tebakan generik+Realtek |
| `cdata.toml` | FD512/FD511 single-band |
| `vsol.toml`, `tenda.toml`, `hioso-netlink.toml` | TR-098 generik; ID Hioso lama dipertahankan, Netlink kini terpisah |
| `tp-link.toml` | WiFi password `X_TP_PreSharedKey` |
| `mikrotik-routeros.toml` | Router TR-181, identity/architecture/WiFi client count; optik dimatikan |
| `zyxel-tr181.toml` | Zyxel TR-181 + system contact; optik standar TR-181 |
| `realtek-xpon.toml` | Manufacturer Realtek/Syrotech/OptiLink, model V2802/V2804/HG323; optik CMCC/CT-COM/Realtek |
| `hsgq.toml`, `netlink.toml` | Label/match Indonesia/Realtek, mewarisi `realtek-xpon` |
| `bdcom.toml` | GP1702–GP1706/P1501, `X_RTK_ServiceType/IGMPProxy`; VLAN hanya custom firmware |
| `raisecom.toml`, `skyworth.toml` | Match/label pasaran Indonesia di atas generik; path spesifik nihil |
| `global.toml` | GL-01/XP02/Global F670L; F670L model saja tetap ZTE |
| `calix.toml` | OUI `487746`, User.2 admin, remote access, quirk discovery |
| `smartrg.toml` | SmartRG legacy TR-098, support password, Broadcom ACL/ifname |
| `dzs-zhone.toml` | HX2466GN/zNID, PPPoE username vendor path, quirk discovery |
| `comtrend.toml` | ACL akses IP Comtrend/Broadcom |
| `teltonika.toml` | Router LTE/AP subset TR-181, metrik mobile; optik dimatikan |

Profil generik TR-098 kini 59 parameter efektif (termasuk parameter
WAN write tier detail untuk wizard Create WAN; ZTE 64, Huawei 60,
FiberHome 60). Parameter WAN write tidak masuk refresh core/standard.

Total **26 profil bawaan** (2 generic + 24 vendor/alias). Instalasi lama:
profil baru masuk saat seed first-run; database existing perlu Reload Profil
agar vendor baru dan pemisahan Netlink dari Hioso diterapkan.

Path berasal dari referensi GitHub/docs yang sudah ditest pihak lain
(preset/provision produksi, lab F670L, forum operator, standar Broadband
Forum, profil AliJayaNet/Fajriyandi sebagai fakta path) dengan kelas bukti
A/B/C per path — lihat [PATH-REFERENCES.md](PATH-REFERENCES.md). Kelas A/B
berarti teruji di perangkat orang lain, **belum terverifikasi live** di
firmware juragan.
Urutan verifikasi yang disarankan: F670L → F660 → F609 → HG824H → GM220 → CData,
pakai Test Path per path optik/SSID/WAN, lalu betulkan registry dari dashboard.
Validasi file: `satset-acs --check-profiles profiles`.
