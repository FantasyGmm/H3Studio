// Optional Intel VPL 2.13+ video processor, using only the hardware dispatcher.
// Wire format is tightly packed NV12. Surface pitch and allocation are aligned.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <dxgi.h>
#include <vpl/mfxdispatcher.h>
#include <vpl/mfxvideo.h>
#include <io.h>
#include <fcntl.h>
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <stdexcept>
#include <string>
#include <vector>

namespace fs=std::filesystem;
static void check(mfxStatus status,const char* stage){
    // Warnings include software acceleration and filters skipped by a driver.
    if(status!=MFX_ERR_NONE)throw std::runtime_error(std::string(stage)+" ("+std::to_string(status)+")");
}
static HMODULE library(){
    wchar_t path[32768];DWORD n=GetModuleFileNameW(nullptr,path,32768);
    if(!n||n>=32768)throw std::runtime_error("worker path");
    auto base=fs::path(path).parent_path();
    SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32|LOAD_LIBRARY_SEARCH_USER_DIRS);
    for(auto name:{L"libvpl.dll",L"libvpl64.dll",L"vpl.dll"}){
        HMODULE dll=LoadLibraryExW((base/name).c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!dll)dll=LoadLibraryExW(name,nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(dll)return dll;
    }
    throw std::runtime_error("Intel VPL dispatcher unavailable");
}
template<class T>T entry(HMODULE module,const char *symbol){
    auto ptr=GetProcAddress(module,symbol);
    if(!ptr)throw std::runtime_error(symbol);
    return reinterpret_cast<T>(ptr);
}
struct VPL {
    HMODULE lib=library();
#define M(name) decltype(&::name) name=entry<decltype(&::name)>(lib,#name);
    M(MFXLoad) M(MFXUnload) M(MFXEnumImplementations) M(MFXDispReleaseImplDescription)
    M(MFXCreateSession) M(MFXClose) M(MFXVideoVPP_Query) M(MFXVideoVPP_QueryIOSurf)
    M(MFXVideoVPP_Init) M(MFXVideoVPP_RunFrameVPPAsync) M(MFXVideoCORE_SyncOperation)
    M(MFXVideoVPP_Close)
#undef M
    mfxLoader loader=nullptr;
    mfxSession session=nullptr;
    void open(unsigned device){
        IDXGIFactory1 *factory=nullptr;
        if(FAILED(CreateDXGIFactory1(__uuidof(IDXGIFactory1),reinterpret_cast<void**>(&factory))))throw std::runtime_error("DXGI");
        IDXGIAdapter1* adapter=nullptr;auto hr=factory->EnumAdapters1(device,&adapter);factory->Release();
        if(FAILED(hr))throw std::runtime_error("DXGI adapter");
        DXGI_ADAPTER_DESC1 desc{};hr=adapter->GetDesc1(&desc);adapter->Release();
        if(FAILED(hr)||desc.VendorId!=0x8086)throw std::runtime_error("Intel adapter not found");
        loader=MFXLoad();if(!loader)throw std::runtime_error("MFXLoad");
        for(mfxU32 i=0;i<64;i++){
            mfxHDL info=nullptr;
            if(MFXEnumImplementations(loader,i,MFX_IMPLCAPS_IMPLDESCSTRUCTURE,&info)!=MFX_ERR_NONE)break;
            auto impl=static_cast<mfxImplDescription*>(info);
            bool hardware=impl->Impl==MFX_IMPL_TYPE_HARDWARE&&impl->VendorID==0x8086&&
                impl->AccelerationMode==MFX_ACCEL_MODE_VIA_D3D11&&impl->ApiVersion.Version>=((2u<<16)|13u);
            auto version=impl->ApiVersion;
            MFXDispReleaseImplDescription(loader,info);
            if(!hardware)continue;
            if(MFXEnumImplementations(loader,i,MFX_IMPLCAPS_DEVICE_ID_EXTENDED,&info)!=MFX_ERR_NONE)continue;
            auto id=static_cast<mfxExtendedDeviceId*>(info);
            bool matched=id->LUIDValid&&!memcmp(id->DeviceLUID,&desc.AdapterLuid,8);
            MFXDispReleaseImplDescription(loader,info);
            if(matched&&MFXCreateSession(loader,i,&session)==MFX_ERR_NONE){
                fprintf(stderr,"VPL %u.%u DXGI %u\n",version.Major,version.Minor,device);return;
            }
        }
        throw std::runtime_error("no matching D3D11 hardware implementation");
    }
    ~VPL(){if(session){MFXVideoVPP_Close(session);MFXClose(session);}if(loader)MFXUnload(loader);}
};
static mfxFrameInfo info(int w,int h,int n,int d){
    if(w<16||w>8192||h<16||h>8192||(w|h)&1||n<=0||d<=0)throw std::runtime_error("dimensions or time base");
    mfxFrameInfo f{};f.FourCC=MFX_FOURCC_NV12;f.ChromaFormat=MFX_CHROMAFORMAT_YUV420;
    f.PicStruct=MFX_PICSTRUCT_PROGRESSIVE;f.Width=(w+31)&~31;f.Height=(h+31)&~31;f.CropW=w;f.CropH=h;
    f.FrameRateExtN=n;f.FrameRateExtD=d;return f;
}
struct Frame{
    mfxFrameSurface1 s{};std::vector<mfxU8> storage;
    void init(mfxFrameInfo f){
        s.Info=f;storage.resize(f.Width*f.Height*3/2+64);
        auto p=(uintptr_t(storage.data())+63)&~uintptr_t(63);
        s.Data.Y=reinterpret_cast<mfxU8*>(p);s.Data.UV=s.Data.Y+f.Width*f.Height;s.Data.Pitch=f.Width;
    }
    bool transfer(bool read){
        for(int i=0;i<s.Info.CropH*3/2;++i){
            auto row=i<s.Info.CropH?s.Data.Y+i*s.Data.Pitch:s.Data.UV+(i-s.Info.CropH)*s.Data.Pitch;
            auto size=s.Info.CropW;size_t n=read?fread(row,1,size,stdin):fwrite(row,1,size,stdout);
            if(read&&i==0&&!n&&feof(stdin))return false;
            if(n!=size)throw std::runtime_error("pipe");
        }return true;
    }
};
static int run(int argc,char**argv){
    if(argc!=15)throw std::runtime_error("arguments");
    auto a=[&](int i){return std::stoi(argv[i]);};
    VPL v;v.open(a(1));
    bool interpolate=a(6)>=0;int count=a(14);
    mfxExtVPPAISuperResolution sr{};sr.Header={MFX_EXTBUFF_VPP_AI_SUPER_RESOLUTION,sizeof(sr)};sr.SRMode=MFX_AI_SUPER_RESOLUTION_MODE_DEFAULT;
    mfxExtVPPAIFrameInterpolation fi{};fi.Header={MFX_EXTBUFF_VPP_AI_FRAME_INTERPOLATION,sizeof(fi)};fi.FIMode=MFX_AI_FRAME_INTERPOLATION_MODE_DEFAULT;fi.EnableScd=1;
    auto srOut=sr;auto fiOut=fi;
    mfxExtBuffer* input[]={&fi.Header,&sr.Header},*output[]={&fiOut.Header,&srOut.Header};
    mfxVideoParam requested{};requested.AsyncDepth=1;
    requested.IOPattern=MFX_IOPATTERN_IN_SYSTEM_MEMORY|MFX_IOPATTERN_OUT_SYSTEM_MEMORY;
    requested.vpp.In=info(a(2),a(3),a(10),a(11));requested.vpp.Out=info(a(4),a(5),a(12),a(13));
    requested.ExtParam=input+(interpolate?0:1);requested.NumExtParam=unsigned(interpolate)+unsigned(a(7)>0);
    if(!requested.NumExtParam)throw std::runtime_error("no filter");
    auto confirmed=requested;confirmed.ExtParam=output+(interpolate?0:1);
    check(v.MFXVideoVPP_Query(v.session,&requested,&confirmed),"query");
    if((interpolate&&fiOut.FIMode==0)||(a(7)>0&&srOut.SRMode==0))throw std::runtime_error("filter disabled");
    mfxFrameAllocRequest req[2]{};
    check(v.MFXVideoVPP_QueryIOSurf(v.session,&confirmed,req),"surface query");
    check(v.MFXVideoVPP_Init(v.session,&confirmed),"init");
    if(req[0].NumFrameSuggested>24)throw std::runtime_error("excessive surface pool");
    std::vector<Frame> pool(std::max(4,int(req[0].NumFrameSuggested)+1));
    for(auto &frame:pool)frame.init(confirmed.vpp.In);
    Frame out;out.init(confirmed.vpp.Out);
    int sent=0,received=0;
    bool drain=false;
    while(true){
        Frame* in=nullptr;
        if(!drain){
            for(auto &f:pool)if(!f.s.Data.Locked){in=&f;break;}
            if(!in)throw std::runtime_error("surface pool exhausted");
            if(!in->transfer(true)){in=nullptr;drain=true;}
            else{in->s.Data.TimeStamp=mfxU64(sent)*90000*a(11)/a(10);in->s.Data.FrameOrder=sent++;}
        }
        for(unsigned loops=0;;loops++){
            if(loops>5000)throw std::runtime_error("VPP stalled");
            mfxSyncPoint sync=nullptr;
            auto st=v.MFXVideoVPP_RunFrameVPPAsync(v.session,in?&in->s:nullptr,&out.s,nullptr,&sync);
            if(st==MFX_WRN_DEVICE_BUSY){Sleep(2);continue;}
            if(st==MFX_ERR_MORE_DATA)break;
            if(st!=MFX_ERR_MORE_SURFACE)check(st,"processing");
            if(!sync)throw std::runtime_error("missing output");
            check(v.MFXVideoCORE_SyncOperation(v.session,sync,10000),"sync");
            if(received<count)out.transfer(false);
            ++received;
            if(st!=MFX_ERR_MORE_SURFACE)break;
        }
        if(drain)break;
    }
    if(received<count)throw std::runtime_error("incomplete VPP output");
    return fflush(stdout)?2:0;
}
int main(int argc,char **argv){
    _setmode(_fileno(stdin),_O_BINARY);_setmode(_fileno(stdout),_O_BINARY);
    try{return run(argc,argv);}
    catch(const std::exception &e){fprintf(stderr,"H3_ERROR VPL %s\n",e.what());return 1;}
}