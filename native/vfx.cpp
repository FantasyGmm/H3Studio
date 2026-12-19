// Optional Windows x64 worker. Only the documented C ABI is used.
// One packed little-endian RGB10A2 frame per read/write, no container headers.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <fcntl.h>
#include <io.h>
#include <cstdint>
#include <cstdio>
#include <vector>
#include <string>
#include <algorithm>
#include <cmath>
#include <memory>
#include <stdexcept>
#include <fstream>
#include <filesystem>
namespace fs = std::filesystem;
using Frame = std::vector<uint32_t>;
using Handle = void*;
static const char* stage = "vfx";
static FILE *sink;
struct Image {
    unsigned width, height, pitch;
    int format, type;
    unsigned char pixelBytes, componentBytes, channels, planar, memory, color, reserved[2];
    void *pixels, *owner;
    void (*release)(void*);
    uint64_t bytes;
};
static_assert(sizeof(Image)==64 && sizeof(void*)==8);
template<typename F> F symbol(HMODULE module, const char *name) {
    auto fn = GetProcAddress(module,name);
    if(!fn) throw std::runtime_error(std::string("API ")+name);
    return reinterpret_cast<F>(fn);
}
static void check(int code,const char *what) {
    if(code) throw std::runtime_error(std::string(what)+" ("+std::to_string(code)+")");
}
static HMODULE library(const fs::path &dir, const wchar_t *name) {
    auto handle = LoadLibraryExW((dir/name).c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    if(!handle) throw std::runtime_error("runtime "+(dir/name).filename().string()+" "+std::to_string(GetLastError()));
    return handle;
}
struct SDK {
    HMODULE fx,cv,rt;
    int (*alloc)(Image*,unsigned,unsigned,int,int,unsigned,unsigned,unsigned);
    void (*dealloc)(Image*);
    int (*copy)(void*,size_t,const void*,size_t,size_t,size_t,int);
    int (*create)(const char*,Handle*);
    void (*destroy)(Handle);
    int (*setU)(Handle,const char*,unsigned);
    int (*setF)(Handle,const char*,float);
    int (*image)(Handle,const char*,Image*);
    int (*stream)(Handle,const char*,Handle);
    int (*load)(Handle);
    int (*run)(Handle,int);
    int (*sync)(Handle);
    int (*release)(Handle);
    Handle queue=nullptr;
    unsigned format=0,type=0,layout=0;
    SDK(int device) {
        wchar_t path[32768];
        DWORD n=GetModuleFileNameW(nullptr,path,32768);
        if(!n || n>=32768) throw std::runtime_error("worker path");
        auto libs=fs::path(path).parent_path().parent_path()/L"vfx"/L"nvvfx"/L"libs";
        if(!SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32|LOAD_LIBRARY_SEARCH_USER_DIRS)||!AddDllDirectory(libs.c_str()))
            throw std::runtime_error("DLL directory");
        rt=library(libs,L"cudart64_12.dll");
        check(symbol<int(*)(int)>(rt,"cudaSetDevice")(device),"cudaSetDevice");
        cv=library(libs,L"NVCVImage.dll");
        fx=library(libs,L"NVVideoEffects.dll");
        // Resolve DXGI_FORMAT_R10G10B10A2_UNORM through the installed runtime.
        check(symbol<int(*)(int,unsigned*,unsigned*,unsigned*)>(cv,"NvCVImage_FromD3DFormat")(24,&format,&type,&layout),"RGB10A2 format");
        alloc=symbol<decltype(alloc)>(cv,"NvCVImage_Alloc");
        dealloc=symbol<decltype(dealloc)>(cv,"NvCVImage_Dealloc");
        copy=symbol<decltype(copy)>(rt,"cudaMemcpy2D");
        create=symbol<decltype(create)>(fx,"NvVFX_CreateEffect");
        destroy=symbol<decltype(destroy)>(fx,"NvVFX_DestroyEffect");
        setU=symbol<decltype(setU)>(fx,"NvVFX_SetU32");
        setF=symbol<decltype(setF)>(fx,"NvVFX_SetF32");
        image=symbol<decltype(image)>(fx,"NvVFX_SetImage");
        stream=symbol<decltype(stream)>(fx,"NvVFX_SetCudaStream");
        load=symbol<decltype(load)>(fx,"NvVFX_Load");
        run=symbol<decltype(run)>(fx,"NvVFX_Run");
        sync=symbol<decltype(sync)>(fx,"NvVFX_CudaStreamSynchronize");
        release=symbol<decltype(release)>(fx,"NvVFX_CudaStreamDestroy");
        unsigned version=0;
        check(symbol<int(*)(unsigned*)>(fx,"NvVFX_GetVersion")(&version),"version");
        fprintf(stderr,"VFX SDK %08x device %d\n",version,device);
        check(symbol<int(*)(Handle*)>(fx,"NvVFX_CudaStreamCreate")(&queue),"stream");
    }
    ~SDK(){if(queue)release(queue);}
};
struct Surface {
    SDK &sdk;
    Image img{};
    Surface(SDK &s,int w,int h):sdk(s) {
        // NVCV_RGB10A2, NVCV_P32, interleaved, CUDA, 32-byte row alignment.
        check(sdk.alloc(&img,w,h,sdk.format,sdk.type,sdk.layout,1,32),"alloc RGB10A2");
        if(!img.pixels||img.width!=unsigned(w)||img.height!=unsigned(h)||img.pitch<w*4u||img.pixelBytes!=4)
            throw std::runtime_error("invalid RGB10A2 surface");
    }
    ~Surface(){sdk.dealloc(&img);}
    void upload(const Frame &f){
        check(sdk.copy(img.pixels,img.pitch,f.data(),img.width*4,img.width*4,img.height,1),"upload");
    }
    void output(Frame &f){
        check(sdk.sync(sdk.queue),"synchronize");
        check(sdk.copy(f.data(),img.width*4,img.pixels,img.pitch,img.width*4,img.height,2),"download");
        if(fwrite(f.data(),4,f.size(),sink)!=f.size())throw std::runtime_error("output pipe");
    }
};
struct Effect {
    SDK &sdk;
    Handle effect=nullptr;
    const char *id;
    Effect(SDK &s,const char *name):sdk(s),id(name){
        stage=id;
        check(sdk.create(name,&effect),"create");
        check(sdk.stream(effect,"CudaStream",sdk.queue),"CudaStream");
    }
    ~Effect(){if(effect)sdk.destroy(effect);}
    void u(const char *k,unsigned v){check(sdk.setU(effect,k,v),k);}
    void f(const char *k,float v){check(sdk.setF(effect,k,v),k);}
    void bind(const char *k,Surface &a){check(sdk.image(effect,k,&a.img),k);}
    void load(){check(sdk.load(effect),"load");}
    void run(){stage=id;check(sdk.run(effect,0),"inference");}
};
static bool read_frame(Frame &a){
    size_t n=fread(a.data(),4,a.size(),stdin);
    if(!n&&feof(stdin))return false;
    if(n!=a.size())throw std::runtime_error("truncated input");
    for(auto &v:a)v|=0xc0000000u;
    return true;
}
static bool cut(const Frame &a,const Frame &b){
    uint64_t diff=0,n=0;
    for(size_t i=0;i<a.size();i+=53)for(int k:{0,10,20}){
        diff+=std::abs(int((a[i]>>k)&1023)-int((b[i]>>k)&1023)); ++n;
    }
    return diff>n*300;
}
static int worker(int argc,char **argv){
    // gpu width height outWidth outHeight vfg(-1=off) vsr(0=off) strength nits(0=off)
    // inputNum inputDen outputNum outputDen targetFrames [presentation timestamps in seconds]
    if(argc<15)throw std::runtime_error("arguments");
    auto arg=[&](int i){return std::stoi(argv[i]);};
    int gpu=arg(1),w=arg(2),h=arg(3),ow=arg(4),oh=arg(5),mode=arg(6),quality=arg(7),strength=arg(8),nits=arg(9);
    double from=double(arg(10))/arg(11),to=double(arg(12))/arg(13);
    int count=arg(14);
    if(w<16||h<16||ow<w||oh<h||ow>8192||oh>8192||(!quality&&(ow!=w||oh!=h))||
       from<=0||to<=0||!std::isfinite(from+to)||count<1||count>10000000||mode>2||
       (nits&&(nits<400||nits>2000))||strength<0||strength>100)throw std::runtime_error("parameters");
    SDK sdk(gpu);
    Surface a(sdk,w,h),b(sdk,w,h),mid(sdk,w,h);
    std::unique_ptr<Surface> enlarged,hdr;
    std::unique_ptr<Effect> flow,sr,tone;
    if(mode>=0){
        flow=std::make_unique<Effect>(sdk,"VideoFrameGeneration");
        flow->u("InputWidth",w);flow->u("InputHeight",h);flow->u("Mode",mode);
        flow->u("AutomaticShotChangeDetectionEnabled",1);flow->load();
        flow->bind("DstImage0",mid);
        flow->bind("SrcImage0",a);flow->bind("SrcImage1",b);
    }
    if(quality){
        sr=std::make_unique<Effect>(sdk,"VideoSuperRes");
        enlarged=std::make_unique<Surface>(sdk,ow,oh);
        sr->u("ImageEncodingMode",1);sr->u("QualityLevel",quality);sr->f("Strength",strength*.01f);
        sr->bind("SrcImage0",a);sr->bind("DstImage0",*enlarged);sr->load();
    }
    if(nits){
        tone=std::make_unique<Effect>(sdk,"TrueHDR");
        hdr=std::make_unique<Surface>(sdk,ow,oh);
        tone->u("Luminance",nits);tone->bind("SrcImage0",quality?*enlarged:a);
        tone->bind("DstImage0",*hdr);tone->load();
    }
    Frame x(w*h),y(w*h),out(ow*oh);
    int produced=0;
    auto emit=[&](Surface &input){
        Surface* cur=&input;
        if(sr){stage=sr->id;sr->bind("SrcImage0",*cur);sr->run();cur=enlarged.get();}
        if(tone){stage=tone->id;tone->bind("SrcImage0",*cur);tone->run();cur=hdr.get();}
        cur->output(out); ++produced;
    };
    std::ifstream times;
    if(argc>15){times.open(argv[15]);if(!times) throw std::runtime_error("timestamps");}
    if(!read_frame(x))throw std::runtime_error("empty input");
    a.upload(x);
    if(!flow){
        emit(a);
        while(read_frame(x)){a.upload(x);emit(a);}
    } else {
        double left=0,right=0;int index=0;
        if(times.is_open()&&!(times>>left))throw std::runtime_error("first PTS");
        Surface *prev=&a,*next=&b;
        while(read_frame(y)){
            stage=flow->id;
            ++index;
            if(times.is_open()){
                if(!(times>>right)||right<=left)throw std::runtime_error("invalid PTS");
            }else right=index/from;
            next->upload(y);
            bool change=cut(x,y);
            flow->bind("SrcImage0",*prev);flow->bind("SrcImage1",*next);
            flow->u("ShotChange",change?1:0);
            while(produced<count&&produced/to<right-1e-7){
                double t=(produced/to-left)/(right-left);
                if(t<1e-6 || change){emit(change&&t>=0.5?*next:*prev);continue;}
                if(t>=0.999999){emit(*next);continue;}
                stage=flow->id;
                flow->u("FrameMultiplier",0);flow->f("Timestep",float(t));flow->run();emit(mid);
            }
            std::swap(prev,next);x.swap(y);left=right;
        }
        if(count-produced>std::ceil(to/from)+2)throw std::runtime_error("missing frames");
        while(produced<count)emit(*prev);
    }
    if(produced!=count) throw std::runtime_error("frame count "+std::to_string(produced)+"/"+std::to_string(count));
    return fflush(sink)?2:0;
}
int main(int argc,char **argv){
    _setmode(_fileno(stdin),_O_BINARY);_setmode(_fileno(stdout),_O_BINARY);
    sink=_fdopen(_dup(_fileno(stdout)),"wb");_dup2(_fileno(stderr),_fileno(stdout));
    try{return worker(argc,argv);}
    catch(const std::exception &e){fprintf(stderr,"H3_ERROR %s %s\n",stage,e.what());return 1;}
}
