// .NET Framework adapter for the installed Gigabyte EasyTuneEngineService.
// No raw device I/O. A single read-only temperature sample is published per second.
using System;
using System.Diagnostics;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Reflection;
using System.Threading;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;

[assembly: AssemblyTitle("Pulse Panel CPU temperature")]
[assembly: AssemblyProduct("Pulse Panel")]
[assembly: AssemblyVersion("0.4.0.0")]
class CpuMonitor {
    const string Prefix = "Gigabyte.EnvironmentControl.Common.HardwareMonitor.";
    static int Main(string[] args) {
        int pid;
        if(args.Length!=1 || !Int32.TryParse(args[0],out pid)) return 2;
        try {
            using(var parent=Process.GetProcessById(pid)) {
                if(parent.SessionId!=Process.GetCurrentProcess().SessionId) return 3;
                var acl=new MemoryMappedFileSecurity();
                acl.AddAccessRule(new AccessRule<MemoryMappedFileRights>(WindowsIdentity.GetCurrent().User, MemoryMappedFileRights.FullControl, AccessControlType.Allow));
                using(var map=MemoryMappedFile.CreateNew(@"Local\PulsePanel.GbtCpu.v1",8,MemoryMappedFileAccess.ReadWrite,MemoryMappedFileOptions.None,acl,HandleInheritability.None))
                using(var view=map.CreateViewAccessor()) {
                    var dir=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),@"GIGABYTE\EasyTuneEngineService");
                    var common=Assembly.LoadFrom(Path.Combine(dir,"Gigabyte.EnvironmentControl.Common.dll"));
                    var engine=Assembly.LoadFrom(Path.Combine(dir,"Gigabyte.Engine.EnvironmentControl.dll"));
                    AppDomain.CurrentDomain.AssemblyResolve += delegate(object sender, ResolveEventArgs e) {
                        string name=new AssemblyName(e.Name).Name;
                        if(name==common.GetName().Name) return common;
                        if(name==engine.GetName().Name) return engine;
                        return null;
                    };
                    var module=engine.GetType("Gigabyte.Engine.EnvironmentControl.HardwareMonitor.HardwareMonitorControlModule",true);
                    var items=common.GetType(Prefix+"HardwareMonitoredDataCollection",true);
                    var kind=common.GetType(Prefix+"SensorTypes",true);
                    var source=common.GetType(Prefix+"HardwareMonitorSourceTypes",true);
                    var get=module.GetMethod("GetCurrentMonitoredData",new Type[]{kind,items.MakeByRefType()});
                    var sensor=common.GetType(Prefix+"HardwareMonitoredData",true);
                    using(var h=(IDisposable)Activator.CreateInstance(module)) {
                        bool initialized=false;
                        int failures=0;
                        while(!parent.HasExited) {
                            int temp=0;
                            try {
                                var inputs=new object[]{Enum.Parse(kind,"Temperature"),Activator.CreateInstance(items)};
                                get.Invoke(h,inputs);
                                int count=(int)items.GetProperty("Count").GetValue(inputs[1],null);
                                if(count==0 && !initialized) {
                                    initialized=true;
                                    module.GetMethod("Initialize",new Type[]{source}).Invoke(h,new object[]{Enum.Parse(source,"HwRegister")});
                                }
                                for(int i=0;i<count;i++) {
                                    var item=items.GetProperty("Item").GetValue(inputs[1],new object[]{i});
                                    if(!String.Equals(Convert.ToString(sensor.GetProperty("Title").GetValue(item,null)).Trim(),"CPU",StringComparison.OrdinalIgnoreCase)) continue;
                                    var date=(DateTime)sensor.GetProperty("DetectionTime").GetValue(item,null);
                                    var v=Convert.ToDouble(sensor.GetProperty("Value").GetValue(item,null));
                                    if(Math.Abs((DateTime.Now-date).TotalSeconds)<6 && v>=1 && v<=120) temp=(int)Math.Round(v);
                                    break;
                                }
                            } catch(Exception) {temp=0;}
                            long sample=((long)(uint)Environment.TickCount<<32)|(uint)temp;
                            view.Write(0,sample);
                            if(temp!=0) failures=0;
                            else if(++failures>=12) return 4;
                            if(parent.WaitForExit(1000)) break;
                        }
                    }
                }
            }
            return 0;
        }catch(Exception){return 1;}
    }
}
